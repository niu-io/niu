//! Profile and credential resolution compatible with `@niu-io/agent-connect`.
//!
//! Precedence:
//!   1. Explicit `--url` / `--api-key` flags
//!   2. `NIU_URL` / `NIU_API_KEY` environment variables
//!   3. `NIU_PROFILE` env var -> `.niu-profile` / `.niu/profile` walking up from cwd -> `active-profile`
//!   4. Legacy `<dir>/credential.json`
//!
//! Never prints raw tokens in errors or summaries.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::{env, fs};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SavedCredential {
    pub version: u32,
    pub origin: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_path: String,
    pub token: String,
}

#[derive(Clone, Debug)]
pub struct ResolvedConfig {
    pub origin: String,
    pub base_path: String,
    pub token: Option<String>,
    pub profile: Option<String>,
    pub source: &'static str,
}

impl ResolvedConfig {
    pub fn endpoint(&self, path: &str) -> Result<String, String> {
        let trimmed_base = self.base_path.trim_end_matches('/');
        let rel = if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        let origin = self.origin.trim_end_matches('/');
        let full = format!("{origin}{trimmed_base}{rel}");
        url::Url::parse(&full).map_err(|_| "invalid gateway URL".to_owned())?;
        Ok(full)
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(cred_file) = env::var_os("NIU_CREDENTIAL_FILE")
        && let Some(parent) = Path::new(&cred_file).parent()
        && !parent.as_os_str().is_empty()
    {
        return parent.to_path_buf();
    }
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("niu");
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("niu")
}

pub fn valid_profile_name(raw: &str) -> bool {
    let name = raw.trim();
    if name.is_empty() || name.len() > 40 || name == "." || name == ".." {
        return false;
    }
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

fn find_local_profile(start: &Path) -> Option<String> {
    let mut cur = start.to_path_buf();
    loop {
        for rel in [".niu-profile", ".niu/profile"] {
            let candidate = cur.join(rel);
            if let Ok(raw) = fs::read_to_string(&candidate) {
                let name = raw.trim().to_ascii_lowercase();
                if valid_profile_name(&name) {
                    return Some(name);
                }
            }
        }
        if !cur.pop() {
            return None;
        }
    }
}

fn read_active_profile(base_dir: &Path) -> Option<String> {
    let path = base_dir.join("active-profile");
    let raw = fs::read_to_string(path).ok()?;
    let name = raw.trim().to_ascii_lowercase();
    valid_profile_name(&name).then_some(name)
}

#[cfg(unix)]
fn check_private_mode(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("cannot read credential file metadata: {e}"))?;
    if !meta.file_type().is_file() || meta.file_type().is_symlink() {
        return Err("credential file must be a regular file (not a symlink)".into());
    }
    if meta.mode() & 0o077 != 0 {
        return Err("credential file permissions must be private (0600)".into());
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private_mode(_path: &Path) -> Result<(), String> {
    Ok(())
}

pub fn read_credential_file(path: &Path) -> Result<SavedCredential, String> {
    check_private_mode(path)?;
    let raw =
        fs::read_to_string(path).map_err(|e| format!("failed to read credential file: {e}"))?;
    if raw.len() > 16_384 {
        return Err("credential file exceeds maximum allowed size".into());
    }
    let cred: SavedCredential =
        serde_json::from_str(&raw).map_err(|_| "invalid credential JSON format".to_owned())?;
    if cred.version != 1 {
        return Err("unsupported credential file version".into());
    }
    if !is_niu_token(&cred.token) {
        return Err("invalid credential token format".into());
    }
    let parsed =
        url::Url::parse(&cred.origin).map_err(|_| "invalid credential origin".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("credential origin must use http or https".into());
    }
    Ok(cred)
}

fn is_niu_token(token: &str) -> bool {
    token.strip_prefix("niu_").is_some_and(|rest| {
        rest.len() == 64
            && rest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub fn list_profiles() -> Vec<(String, Option<String>)> {
    let dir = config_dir().join("profiles");
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !valid_profile_name(stem) {
            continue;
        }
        let origin = read_credential_file(&path).ok().map(|c| c.origin);
        out.push((stem.to_owned(), origin));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn active_profile_name() -> Option<String> {
    if let Ok(env_prof) = env::var("NIU_PROFILE") {
        let clean = env_prof.trim().to_ascii_lowercase();
        if valid_profile_name(&clean) {
            return Some(clean);
        }
    }
    if let Ok(cwd) = env::current_dir()
        && let Some(local) = find_local_profile(&cwd)
    {
        return Some(local);
    }
    read_active_profile(&config_dir())
}

pub fn use_profile(name: &str, local: bool) -> Result<PathBuf, String> {
    let clean = name.trim().to_ascii_lowercase();
    if !valid_profile_name(&clean) {
        return Err(
            "profile name must be 1-40 lowercase letters, digits, dots, underscores, or hyphens"
                .into(),
        );
    }
    let profile_path = config_dir().join("profiles").join(format!("{clean}.json"));
    if !profile_path.exists() {
        return Err(format!("profile '{clean}' does not exist"));
    }
    if local {
        let target = env::current_dir()
            .map_err(|e| format!("cannot determine cwd: {e}"))?
            .join(".niu-profile");
        fs::write(&target, format!("{clean}\n"))
            .map_err(|e| format!("failed to write .niu-profile: {e}"))?;
        return Ok(target);
    }
    let active_path = config_dir().join("active-profile");
    write_private_file(&active_path, &format!("{clean}\n"))?;
    Ok(active_path)
}

fn write_private_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create config dir: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    fs::write(path, content).map_err(|e| format!("failed to write file: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("failed to set 0600 permissions: {e}"))?;
    }
    Ok(())
}

pub fn resolve(
    flag_url: Option<&str>,
    flag_key: Option<&str>,
    flag_profile: Option<&str>,
) -> ResolvedConfig {
    let base_dir = config_dir();
    let chosen_profile = flag_profile
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| valid_profile_name(s))
        .or_else(active_profile_name);

    let saved = if let Some(ref prof) = chosen_profile {
        let p = base_dir.join("profiles").join(format!("{prof}.json"));
        read_credential_file(&p)
            .ok()
            .map(|c| (c, Some(prof.clone()), "profile"))
    } else {
        None
    }
    .or_else(|| {
        let legacy = env::var_os("NIU_CREDENTIAL_FILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| base_dir.join("credential.json"));
        read_credential_file(&legacy)
            .ok()
            .map(|c| (c, None, "credential_file"))
    });

    let env_url = env::var("NIU_URL").ok().filter(|s| !s.trim().is_empty());
    let env_key = env::var("NIU_API_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty());

    let (origin, base_path, profile, source) = if let Some(u) = flag_url {
        (u.to_owned(), String::new(), None, "flag")
    } else if let Some(u) = env_url {
        (u, String::new(), None, "env")
    } else if let Some((ref c, ref p, src)) = saved {
        (c.origin.clone(), c.base_path.clone(), p.clone(), src)
    } else {
        ("https://niu.io".to_owned(), String::new(), None, "default")
    };

    let token = flag_key
        .map(str::to_owned)
        .or(env_key)
        .or_else(|| saved.map(|(c, _, _)| c.token));

    ResolvedConfig {
        origin,
        base_path,
        token,
        profile,
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_profile_names_and_builds_endpoints() {
        assert!(valid_profile_name("production"));
        assert!(valid_profile_name("staging-2.local"));
        assert!(!valid_profile_name("../etc"));
        assert!(!valid_profile_name("UPPER"));
        assert!(!valid_profile_name(""));

        let cfg = ResolvedConfig {
            origin: "https://niu.io/".into(),
            base_path: "/gw/".into(),
            token: None,
            profile: Some("production".into()),
            source: "profile",
        };
        assert_eq!(
            cfg.endpoint("/v1/models").unwrap(),
            "https://niu.io/gw/v1/models"
        );
        assert_eq!(
            cfg.endpoint("healthz").unwrap(),
            "https://niu.io/gw/healthz"
        );
    }
}

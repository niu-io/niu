//! One private directory per gateway. Only the owner holding the directory
//! lock can schedule work. Files are discovered at startup, never while another
//! writer is creating them. A torn file cannot authenticate after a crash.
use base64::{Engine, engine::general_purpose::STANDARD};
use niu_storage::GatewayReceipt;
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use uuid::Uuid;

const MAX_FILES: usize = 4096;
const MAX_BYTES: usize = 65536;
const KEY_CHECK: &[u8] = b"niu.gateway.completion.key.v1";
const HEADER: usize = aead::NONCE_LEN;

pub(super) struct Disk {
    dir: PathBuf,
    lock: File,
    key: aead::LessSafeKey,
    occupied: AtomicUsize,
}

#[cfg(unix)]
fn private(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no arguments and returns the effective process UID.
    meta.uid() == unsafe { libc::geteuid() }
        && meta.mode() & 0o077 == 0
        && (meta.is_dir() || (meta.is_file() && meta.nlink() == 1))
}

#[cfg(unix)]
fn lock(dir: &std::path::Path) -> Result<File, ()> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    if !dir.is_absolute() || dir.canonicalize().map_err(|_| ())? != dir {
        return Err(());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir)
        .map_err(|_| ())?;
    // SAFETY: the file owns this open descriptor for the whole call and keeps
    // the advisory lock for the lifetime of this Disk, including blocking I/O.
    if !private(&file.metadata().map_err(|_| ())?)
        || unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0
    {
        return Err(());
    }
    Ok(file)
}

#[cfg(not(unix))]
fn lock(_: &std::path::Path) -> Result<File, ()> {
    Err(())
}

impl Disk {
    pub(super) fn open(
        dir: PathBuf,
        encoded: &str,
        initialize: bool,
    ) -> Result<(Self, Vec<Uuid>), ()> {
        if env::var("NIU_VENDOR_ENCRYPTION_KEY").as_deref() == Ok(encoded) {
            return Err(());
        }
        let raw: [u8; 32] = STANDARD
            .decode(encoded)
            .map_err(|_| ())?
            .try_into()
            .map_err(|_| ())?;
        if raw.iter().all(|byte| *byte == raw[0]) {
            return Err(());
        }
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, &raw).map_err(|_| ())?;
        let lock = lock(&dir)?;
        let mut names = Vec::new();
        let mut marked = false;
        for entry in fs::read_dir(&dir).map_err(|_| ())? {
            let name = entry
                .map_err(|_| ())?
                .file_name()
                .into_string()
                .map_err(|_| ())?;
            let id: Uuid = name
                .strip_suffix(".receipt")
                .ok_or(())?
                .parse()
                .map_err(|_| ())?;
            if name != Self::name(id) {
                return Err(());
            }
            if id.is_nil() {
                marked = true;
            } else {
                if names.len() >= MAX_FILES {
                    return Err(());
                }
                names.push(id);
            }
        }
        let disk = Self {
            dir,
            lock,
            key: aead::LessSafeKey::new(key),
            occupied: AtomicUsize::new(names.len()),
        };
        if !marked {
            if !initialize || !names.is_empty() {
                return Err(());
            }
            disk.write(Uuid::nil(), KEY_CHECK.to_vec())?;
        }
        if disk.read(Uuid::nil())? != KEY_CHECK {
            return Err(());
        }
        Ok((disk, names))
    }

    fn name(id: Uuid) -> String {
        format!("{id}.receipt")
    }

    fn aad(id: Uuid) -> aead::Aad<Vec<u8>> {
        aead::Aad::from(format!("niu.completion.v1/{id}").into_bytes())
    }

    fn write(&self, id: Uuid, mut bytes: Vec<u8>) -> Result<(), ()> {
        if bytes.len() > MAX_BYTES - HEADER - aead::AES_256_GCM.tag_len() {
            return Err(());
        }
        let mut nonce = [0; HEADER];
        SystemRandom::new().fill(&mut nonce).map_err(|_| ())?;
        self.key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                Self::aad(id),
                &mut bytes,
            )
            .map_err(|_| ())?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = options
            .open(self.dir.join(Self::name(id)))
            .map_err(|_| ())?;
        file.write_all(&nonce)
            .and_then(|_| file.write_all(&bytes))
            .and_then(|_| file.sync_all())
            .and_then(|_| self.lock.sync_all())
            .map_err(|_| ())
    }

    fn read(&self, id: Uuid) -> Result<Vec<u8>, ()> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = options
            .open(self.dir.join(Self::name(id)))
            .map_err(|_| ())?;
        let meta = file.metadata().map_err(|_| ())?;
        #[cfg(unix)]
        if !private(&meta) {
            return Err(());
        }
        if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
            return Err(());
        }
        let mut bytes = Vec::new();
        file.take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| ())?;
        if bytes.len() < HEADER || bytes.len() > MAX_BYTES {
            return Err(());
        }
        let (nonce, body) = bytes.split_at_mut(HEADER);
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| ())?;
        let plain = self
            .key
            .open_in_place(nonce, Self::aad(id), body)
            .map_err(|_| ())?;
        Ok(plain.to_owned())
    }

    pub(super) fn append(&self, receipt: &GatewayReceipt) -> Result<Uuid, ()> {
        let id = Uuid::new_v4();
        let bytes = serde_json::to_vec(receipt).map_err(|_| ())?;
        self.occupied
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < MAX_FILES).then_some(n + 1)
            })
            .map_err(|_| ())?;
        if self.write(id, bytes).is_err() {
            // Count even a torn write towards the bound until operator review.
            if matches!(self.dir.join(Self::name(id)).try_exists(), Ok(false)) {
                self.occupied.fetch_sub(1, Ordering::Relaxed);
            }
            return Err(());
        }
        Ok(id)
    }

    pub(super) fn load(&self, id: Uuid) -> Result<GatewayReceipt, ()> {
        serde_json::from_slice(&self.read(id)?).map_err(|_| ())
    }

    pub(super) fn retire(&self, id: Uuid) -> Result<(), ()> {
        fs::remove_file(self.dir.join(Self::name(id))).map_err(|_| ())?;
        self.occupied.fetch_sub(1, Ordering::Relaxed);
        self.lock.sync_all().map_err(|_| ())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;

    fn key() -> String {
        let mut bytes = [0; 32];
        SystemRandom::new().fill(&mut bytes).unwrap();
        STANDARD.encode(bytes)
    }

    #[test]
    fn offline_recovery_requires_the_original_exclusively_owned_volume() {
        let dir = env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("niu-journal-{}", Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let secret = key();
        assert!(Disk::open(dir.clone(), &secret, false).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let (writer, _) = Disk::open(dir.clone(), &secret, true).unwrap();
        assert!(Disk::open(dir.clone(), &secret, false).is_err());
        drop(writer);
        let marker = dir.join(Disk::name(Uuid::nil()));
        let original = fs::read(&marker).unwrap();
        let other = key();
        assert!(Disk::open(dir.clone(), &other, false).is_err());
        assert_eq!(fs::read(&marker).unwrap(), original);
        let (owner, inventory) = Disk::open(dir.clone(), &secret, false).unwrap();
        assert!(inventory.is_empty());
        drop(owner);
        fs::remove_file(marker).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

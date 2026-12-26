//! Unified non-interactive Rust CLI for Niu (`niu`).
//!
//! Conventions:
//!   - Emits JSON when piped (non-TTY) or when `-o json` is supplied.
//!   - Stable exit codes: 0 ok, 1 local error, 2 HTTP 4xx, 3 HTTP 5xx, 4 unreachable.
//!   - Reuses `~/.config/niu/profiles/<name>.json` and `.niu-profile` from `@niu-io/agent-connect`.
//!   - Never prints raw API keys.

mod client;
mod config;
mod decide;
mod launch;

use client::{Client, EXIT_LOCAL_ERROR, EXIT_OK};
use serde_json::{Value, json};
use std::io::IsTerminal;
use std::{env, fs, process};

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Json,
    Text,
}

struct GlobalArgs {
    format: OutputFormat,
    url: Option<String>,
    api_key: Option<String>,
    profile: Option<String>,
    rest: Vec<String>,
}

fn parse_global_flags(args: &[String]) -> Result<GlobalArgs, String> {
    let mut format = if std::io::stdout().is_terminal() {
        OutputFormat::Text
    } else {
        OutputFormat::Json
    };
    let mut url = None;
    let mut api_key = None;
    let mut profile = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                let val = args.get(i + 1).ok_or("missing value for -o/--output")?;
                format = match val.as_str() {
                    "json" => OutputFormat::Json,
                    "text" => OutputFormat::Text,
                    other => return Err(format!("invalid output format '{other}' (json|text)")),
                };
                i += 2;
            }
            "--url" => {
                url = Some(args.get(i + 1).ok_or("missing value for --url")?.clone());
                i += 2;
            }
            "--api-key" => {
                api_key = Some(
                    args.get(i + 1)
                        .ok_or("missing value for --api-key")?
                        .clone(),
                );
                i += 2;
            }
            "--profile" => {
                profile = Some(
                    args.get(i + 1)
                        .ok_or("missing value for --profile")?
                        .clone(),
                );
                i += 2;
            }
            _ => {
                rest.push(args[i].clone());
                i += 1;
            }
        }
    }
    Ok(GlobalArgs {
        format,
        url,
        api_key,
        profile,
        rest,
    })
}

fn emit(format: OutputFormat, value: &Value) {
    match format {
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
            );
        }
        OutputFormat::Text => {
            if let Some(s) = value.as_str() {
                println!("{s}");
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
                );
            }
        }
    }
}

fn fail(format: OutputFormat, code: i32, message: &str) -> ! {
    if format == OutputFormat::Json {
        emit(
            format,
            &json!({ "ok": false, "exit_code": code, "error": message }),
        );
    } else {
        eprintln!("error: {message}");
    }
    process::exit(code);
}

#[tokio::main]
async fn main() {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let GlobalArgs {
        format,
        url: flag_url,
        api_key: flag_key,
        profile: flag_profile,
        rest: args,
    } = match parse_global_flags(&raw_args) {
        Ok(parsed) => parsed,
        Err(e) => fail(OutputFormat::Json, EXIT_LOCAL_ERROR, &e),
    };
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage(format);
        process::exit(EXIT_OK);
    };
    let rest = &args[1..];
    let cfg = config::resolve(
        flag_url.as_deref(),
        flag_key.as_deref(),
        flag_profile.as_deref(),
    );

    match cmd {
        "version" | "--version" | "-V" => {
            emit(
                format,
                &json!({ "name": "niu", "version": env!("CARGO_PKG_VERSION") }),
            );
        }
        "help" | "--help" | "-h" => print_usage(format),
        "profile" => handle_profile(format, rest),
        "launch" => handle_launch(format, &cfg, rest),
        "status" => {
            let client = build_client(format, cfg);
            let health = client.send("GET", "/healthz", None, false).await;
            let ready = client.send("GET", "/readyz", None, false).await;
            let (code, payload) = match (health, ready) {
                (Ok(h), Ok(r)) => {
                    let exit = if h.exit_code() != EXIT_OK {
                        h.exit_code()
                    } else {
                        r.exit_code()
                    };
                    (
                        exit,
                        json!({
                            "ok": exit == EXIT_OK,
                            "origin": client.config().origin,
                            "profile": client.config().profile,
                            "config_source": client.config().source,
                            "has_credential": client.config().token.is_some(),
                            "healthz": { "status": h.status, "body": h.body },
                            "readyz": { "status": r.status, "body": r.body },
                        }),
                    )
                }
                (Err((c, e)), _) | (_, Err((c, e))) => fail(format, c, &e),
            };
            emit(format, &payload);
            process::exit(code);
        }
        "doctor" => {
            let client = build_client(format, cfg);
            let mut checks = serde_json::Map::new();
            let mut worst = EXIT_OK;
            match client.send("GET", "/healthz", None, false).await {
                Ok(r) => {
                    checks.insert(
                        "healthz".into(),
                        json!({ "ok": r.exit_code() == 0, "status": r.status }),
                    );
                    if r.exit_code() != 0 {
                        worst = worst.max(r.exit_code());
                    }
                }
                Err((c, e)) => {
                    checks.insert("healthz".into(), json!({ "ok": false, "error": e }));
                    worst = worst.max(c);
                }
            }
            match client.send("GET", "/catalog/v1/models", None, false).await {
                Ok(r) => {
                    let count = r.body.get("data").and_then(Value::as_array).map(Vec::len);
                    let callable = r.body.get("data").and_then(Value::as_array).map(|arr| {
                        arr.iter()
                            .filter(|m| m.get("callable").and_then(Value::as_bool) == Some(true))
                            .count()
                    });
                    checks.insert("catalog".into(), json!({ "ok": r.exit_code() == 0, "status": r.status, "models": count, "callable": callable }));
                    if r.exit_code() != 0 {
                        worst = worst.max(r.exit_code());
                    }
                }
                Err((c, e)) => {
                    checks.insert("catalog".into(), json!({ "ok": false, "error": e }));
                    worst = worst.max(c);
                }
            }
            if client.config().token.is_some() {
                match client.send("GET", "/v1/auth/key", None, true).await {
                    Ok(r) => {
                        checks.insert("key".into(), json!({ "ok": r.exit_code() == 0, "status": r.status, "scope": r.body }));
                        if r.exit_code() != 0 {
                            worst = worst.max(r.exit_code());
                        }
                    }
                    Err((c, e)) => {
                        checks.insert("key".into(), json!({ "ok": false, "error": e }));
                        worst = worst.max(c);
                    }
                }
                match client.send("GET", "/v1/credits", None, true).await {
                    Ok(r) => {
                        checks.insert("credits".into(), json!({ "ok": r.exit_code() == 0, "status": r.status, "credits": r.body }));
                        if r.exit_code() != 0 {
                            worst = worst.max(r.exit_code());
                        }
                    }
                    Err((c, e)) => {
                        checks.insert("credits".into(), json!({ "ok": false, "error": e }));
                        worst = worst.max(c);
                    }
                }
            } else {
                checks.insert(
                    "key".into(),
                    json!({ "ok": false, "error": "no credential configured" }),
                );
            }
            emit(
                format,
                &json!({
                    "ok": worst == EXIT_OK,
                    "origin": client.config().origin,
                    "profile": client.config().profile,
                    "checks": checks,
                }),
            );
            process::exit(worst);
        }
        "models" => {
            let scoped = rest.iter().any(|a| a == "--scoped");
            let callable_only = rest.iter().any(|a| a == "--callable");
            let query = find_flag(rest, "--query");
            let path = if scoped {
                "/v1/models"
            } else {
                "/catalog/v1/models"
            };
            let client = build_client(format, cfg);
            match client.send("GET", path, None, scoped).await {
                Ok(mut r) => {
                    if let Some(arr) = r.body.get_mut("data").and_then(Value::as_array_mut) {
                        if callable_only {
                            arr.retain(|m| {
                                m.get("callable").and_then(Value::as_bool) == Some(true)
                            });
                        }
                        if let Some(q) = query {
                            let ql = q.to_ascii_lowercase();
                            arr.retain(|m| {
                                m.get("id")
                                    .and_then(Value::as_str)
                                    .is_some_and(|id| id.to_ascii_lowercase().contains(&ql))
                            });
                        }
                    }
                    emit(format, &r.body);
                    process::exit(r.exit_code());
                }
                Err((c, e)) => fail(format, c, &e),
            }
        }
        "chat" => {
            let Some(model) = rest.first() else {
                fail(
                    format,
                    EXIT_LOCAL_ERROR,
                    "usage: niu chat <model> -m <message> [--system <s>]",
                );
            };
            let Some(message) = find_flag(rest, "-m").or_else(|| find_flag(rest, "--message"))
            else {
                fail(format, EXIT_LOCAL_ERROR, "missing -m/--message");
            };
            let mut messages = Vec::new();
            if let Some(sys) = find_flag(rest, "--system") {
                messages.push(json!({ "role": "system", "content": sys }));
            }
            messages.push(json!({ "role": "user", "content": message }));
            let body = json!({ "model": model, "messages": messages });
            let client = build_client(format, cfg);
            match client
                .send("POST", "/v1/chat/completions", Some(&body), true)
                .await
            {
                Ok(r) => {
                    emit(format, &r.body);
                    process::exit(r.exit_code());
                }
                Err((c, e)) => fail(format, c, &e),
            }
        }
        "decide" => {
            let Some(model) = rest.first() else {
                fail(
                    format,
                    EXIT_LOCAL_ERROR,
                    "usage: niu decide <model> --input <text|json> -q '<type>:<name>:<instructions>[:opts]'",
                );
            };
            let Some(input) = find_flag(rest, "--input").or_else(|| find_flag(rest, "-i")) else {
                fail(format, EXIT_LOCAL_ERROR, "missing --input/-i");
            };
            let questions = collect_flags(rest, "-q", "--question");
            let body = match decide::build_body(model, input, &questions) {
                Ok(b) => b,
                Err(e) => fail(format, EXIT_LOCAL_ERROR, &e),
            };
            let client = build_client(format, cfg);
            match client
                .send("POST", "/v1/decisions", Some(&body), true)
                .await
            {
                Ok(r) => {
                    emit(format, &r.body);
                    process::exit(r.exit_code());
                }
                Err((c, e)) => fail(format, c, &e),
            }
        }
        "request" => {
            if rest.len() < 2 {
                fail(
                    format,
                    EXIT_LOCAL_ERROR,
                    "usage: niu request <METHOD> <PATH> [--body <json>|--file <path>] [--no-auth]",
                );
            }
            let method = &rest[0];
            let path = &rest[1];
            let no_auth = rest.iter().any(|a| a == "--no-auth");
            let body: Option<Value> = if let Some(raw) = find_flag(rest, "--body") {
                Some(serde_json::from_str(raw).unwrap_or_else(|e| {
                    fail(format, EXIT_LOCAL_ERROR, &format!("invalid JSON body: {e}"))
                }))
            } else if let Some(file) = find_flag(rest, "--file") {
                let text = fs::read_to_string(file).unwrap_or_else(|e| {
                    fail(
                        format,
                        EXIT_LOCAL_ERROR,
                        &format!("failed to read file: {e}"),
                    )
                });
                Some(serde_json::from_str(&text).unwrap_or_else(|e| {
                    fail(
                        format,
                        EXIT_LOCAL_ERROR,
                        &format!("invalid JSON in file: {e}"),
                    )
                }))
            } else {
                None
            };
            let client = build_client(format, cfg);
            match client.send(method, path, body.as_ref(), !no_auth).await {
                Ok(r) => {
                    emit(format, &r.body);
                    process::exit(r.exit_code());
                }
                Err((c, e)) => fail(format, c, &e),
            }
        }
        other => fail(
            format,
            EXIT_LOCAL_ERROR,
            &format!("unknown command '{other}' (run 'niu help')"),
        ),
    }
}

fn build_client(format: OutputFormat, cfg: config::ResolvedConfig) -> Client {
    Client::new(cfg, 60).unwrap_or_else(|e| fail(format, EXIT_LOCAL_ERROR, &e))
}

fn handle_profile(format: OutputFormat, rest: &[String]) {
    let sub = rest.first().map(String::as_str).unwrap_or("list");
    match sub {
        "list" => {
            let active = config::active_profile_name();
            let profiles: Vec<Value> = config::list_profiles()
                .into_iter()
                .map(|(name, origin)| {
                    json!({
                        "name": name,
                        "origin": origin,
                        "active": active.as_deref() == Some(name.as_str()),
                    })
                })
                .collect();
            emit(format, &json!({ "active": active, "profiles": profiles }));
        }
        "current" => {
            emit(format, &json!({ "active": config::active_profile_name() }));
        }
        "use" => {
            let Some(name) = rest.get(1) else {
                fail(
                    format,
                    EXIT_LOCAL_ERROR,
                    "usage: niu profile use <name> [--local]",
                );
            };
            let local = rest.iter().any(|a| a == "--local" || a == "--project");
            match config::use_profile(name, local) {
                Ok(path) => emit(
                    format,
                    &json!({ "ok": true, "active": name, "local": local, "written_to": path.display().to_string() }),
                ),
                Err(e) => fail(format, EXIT_LOCAL_ERROR, &e),
            }
        }
        other => fail(
            format,
            EXIT_LOCAL_ERROR,
            &format!("unknown profile subcommand '{other}'"),
        ),
    }
}

fn handle_launch(format: OutputFormat, cfg: &config::ResolvedConfig, rest: &[String]) {
    let Some(agent) = rest.first() else {
        fail(
            format,
            EXIT_LOCAL_ERROR,
            "usage: niu launch <claude|codex|opencode|aider> [--model <m>] --print",
        );
    };
    let model = find_flag(rest, "--model").or_else(|| find_flag(rest, "-m"));
    match launch::plan(agent, cfg, model) {
        Ok(plan) => {
            emit(format, &plan);
            process::exit(EXIT_OK);
        }
        Err(e) => fail(format, EXIT_LOCAL_ERROR, &e),
    }
}

fn find_flag<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag {
            return args.get(i + 1).map(String::as_str);
        }
        i += 1;
    }
    None
}

fn collect_flags(args: &[String], short: &str, long: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if (args[i] == short || args[i] == long)
            && let Some(val) = args.get(i + 1)
        {
            out.push(val.clone());
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

fn print_usage(format: OutputFormat) {
    emit(
        format,
        &json!({
            "name": "niu",
            "version": env!("CARGO_PKG_VERSION"),
            "global_flags": ["-o json|text", "--url <origin>", "--api-key <key>", "--profile <name>"],
            "commands": [
                "status",
                "doctor",
                "models [--scoped] [--callable] [--query <q>]",
                "chat <model> -m <message> [--system <s>]",
                "decide <model> --input <text|json> -q '<type>:<name>:<instructions>[:opts]'",
                "launch <claude|codex|opencode|aider> [--model <m>] --print",
                "profile <list|current|use <name> [--local]>",
                "request <METHOD> <PATH> [--body <json>|--file <path>] [--no-auth]",
                "version"
            ],
            "exit_codes": { "0": "ok", "1": "local_error", "2": "http_4xx", "3": "http_5xx", "4": "unreachable" }
        }),
    );
}

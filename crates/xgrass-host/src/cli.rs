use std::io::Write as _;
use std::path::PathBuf;

use crate::keys::{DataDirLock, HarnessStore};
use crate::{HostOptions, RunningHost};
use xgrass_core::Config;

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        "xgrass_host=info,xgrass_core=warn,xgrass_harness=warn,xgrass_app=warn".into()
    });
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .try_init();
}

fn exit_error(error: impl std::fmt::Display) -> ! {
    eprintln!("xgrass-harness: {error}");
    std::process::exit(2);
}

fn value_after(args: &[String], index: &mut usize, flag: &str) -> String {
    *index += 1;
    if *index >= args.len() {
        exit_error(format!("missing value for {flag}"));
    }
    args[*index].clone()
}

fn parse_serve_options(args: &[String]) -> HostOptions {
    let mut options = HostOptions::default();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--port" => {
                let value = value_after(args, &mut index, arg);
                options.port = Some(
                    value
                        .parse::<u16>()
                        .unwrap_or_else(|_| exit_error(format!("invalid --port: {value}"))),
                );
            }
            "--bind" => options.bind = Some(value_after(args, &mut index, arg)),
            "--lan" => options.lan = true,
            "--tls-cert" => {
                options.tls_cert = Some(PathBuf::from(value_after(args, &mut index, arg)))
            }
            "--tls-key" => {
                options.tls_key = Some(PathBuf::from(value_after(args, &mut index, arg)))
            }
            "--ui-dir" => options.ui_dir = Some(PathBuf::from(value_after(args, &mut index, arg))),
            "--ensure-key" => options.ensure_key = true,
            "--pipe-shutdown" => options.pipe_shutdown = true,
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => exit_error(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    options
}

fn print_help() {
    println!(
        "xgrass-harness [serve] [--port N] [--bind IP[:PORT]] [--lan] [--tls-cert PEM] [--tls-key PEM] [--ui-dir DIR] [--ensure-key] [--pipe-shutdown]\n\
xgrass-harness keys list|create --name NAME [--token TOKEN]|rename ID --name NAME|revoke ID|copy [--id ID]\n\
xgrass-harness enroll --server-url URL --code CODE [--name NAME]\n\
xgrass-harness login server --url URL --email EMAIL [--password PASS] [--name NAME]\n\
xgrass-harness check-kb-synonyms\n\
xgrass-harness licenses\n\
xgrass-harness status"
    );
}

fn cli_check_kb_synonyms() -> ! {
    match xgrass_core::kb::synonyms::check_embedded() {
        Ok(value) => {
            match serde_json::to_string_pretty(&value) {
                Ok(text) => println!("{text}"),
                Err(error) => exit_error(error),
            }
            std::process::exit(0);
        }
        Err(error) => {
            let report = serde_json::json!({ "ok": false, "error": error });
            if let Ok(text) = serde_json::to_string_pretty(&report) {
                eprintln!("{text}");
            }
            eprintln!("xgrass-harness: check-kb-synonyms failed: {error}");
            std::process::exit(1);
        }
    }
}

fn cli_licenses() -> ! {
    for (title, text) in xgrass_core::kb::synonyms::embedded_license_texts() {
        println!("{title}");
        println!("{}", "=".repeat(title.len()));
        println!("{}", text.trim_end());
        println!();
    }
    println!("Project license: LICENSE (Apache-2.0)");
    println!("Copyright notices: NOTICE");
    println!("Full third-party notices: THIRD_PARTY_NOTICES.md");
    std::process::exit(0);
}

fn open_cli_store() -> (HarnessStore, DataDirLock) {
    let mut config = Config::from_env().unwrap_or_else(|error| exit_error(error));
    if let Err(error) = config.adopt_writable_data_dir() {
        exit_error(error);
    }
    let lock = DataDirLock::acquire(&config.data_dir).unwrap_or_else(|error| exit_error(error));
    let store = HarnessStore::open(&config.data_dir).unwrap_or_else(|error| exit_error(error));
    (store, lock)
}

fn cli_keys(args: &[String]) -> ! {
    let Some(command) = args.first().map(String::as_str) else {
        exit_error("usage: xgrass-harness keys list|create|rename|revoke|copy");
    };
    let (store, _lock) = open_cli_store();
    let result: Result<serde_json::Value, String> = match command {
        "list" => store
            .list_keys()
            .map(|(revision, keys)| serde_json::json!({ "revision": revision, "keys": keys })),
        "create" => {
            let mut name = None;
            let mut token = None;
            let mut index = 1;
            while index < args.len() {
                if args[index] == "--name" {
                    name = Some(value_after(args, &mut index, "--name"));
                } else if args[index] == "--token" {
                    token = Some(value_after(args, &mut index, "--token"));
                } else {
                    exit_error(format!("unknown argument: {}", args[index]));
                }
                index += 1;
            }
            let name = name.unwrap_or_else(|| exit_error("keys create requires --name NAME"));
            store.create_key(&name, token.as_deref()).map(|created| {
                serde_json::json!({
                    "revision": created.revision,
                    "key": created.meta,
                    "token": created.token,
                    "token_once": true,
                })
            })
        }
        "rename" => {
            let id = args
                .get(1)
                .cloned()
                .unwrap_or_else(|| exit_error("keys rename requires ID"));
            let mut name = None;
            let mut index = 2;
            while index < args.len() {
                if args[index] == "--name" {
                    name = Some(value_after(args, &mut index, "--name"));
                } else {
                    exit_error(format!("unknown argument: {}", args[index]));
                }
                index += 1;
            }
            let name = name.unwrap_or_else(|| exit_error("keys rename requires --name NAME"));
            store.rename_key(&id, &name).map(
                |change| serde_json::json!({ "revision": change.revision, "key": change.meta }),
            )
        }
        "revoke" => {
            let id = args
                .get(1)
                .cloned()
                .unwrap_or_else(|| exit_error("keys revoke requires ID"));
            store.revoke_key(&id).map(
                |change| serde_json::json!({ "revision": change.revision, "key": change.meta }),
            )
        }
        "copy" => {
            let mut id = None;
            let mut index = 1;
            while index < args.len() {
                if args[index] == "--id" {
                    id = Some(value_after(args, &mut index, "--id"));
                } else {
                    exit_error(format!("unknown argument: {}", args[index]));
                }
                index += 1;
            }
            let token = match id {
                Some(id) => {
                    let keys = match store.list_keys() {
                        Ok((_, keys)) => keys,
                        Err(error) => exit_error(error),
                    };
                    match keys.into_iter().find(|key| key.id == id) {
                        Some(meta) if meta.revoked_at.is_none() => store.decrypt_key_token(&id),
                        Some(_) => exit_error("key_revoked: refused to copy a revoked key"),
                        None => exit_error("key_not_found: node key does not exist"),
                    }
                }
                None => store.token_for_ensure_key(),
            }
            .unwrap_or_else(|error| exit_error(error));
            // Explicit local copy: the raw token is the only stdout content.
            println!("{token}");
            std::process::exit(0);
        }
        other => exit_error(format!("unknown keys subcommand: {other}")),
    };
    match result {
        Ok(value) => {
            match serde_json::to_string_pretty(&value) {
                Ok(text) => println!("{text}"),
                Err(error) => exit_error(error),
            }
            std::process::exit(0);
        }
        Err(error) => exit_error(error),
    }
}

fn cli_enroll(args: &[String]) -> ! {
    let mut server_url = None;
    let mut code = None;
    let mut name = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--server-url" => server_url = Some(value_after(args, &mut index, "--server-url")),
            "--code" => code = Some(value_after(args, &mut index, "--code")),
            "--name" => name = Some(value_after(args, &mut index, "--name")),
            other => exit_error(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    let server_url = server_url.unwrap_or_else(|| exit_error("enroll requires --server-url"));
    let code = code.unwrap_or_else(|| exit_error("enroll requires --code"));
    let (store, _lock) = open_cli_store();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|error| exit_error(error));
    match runtime.block_on(crate::sync::enroll_with_store(
        &store,
        &server_url,
        &code,
        name,
    )) {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            std::process::exit(0);
        }
        Err(error) => exit_error(error),
    }
}

fn cli_login(args: &[String]) -> ! {
    const USAGE: &str =
        "usage: xgrass-harness login server --url URL --email EMAIL [--password PASS] [--name NAME]";
    let Some(command) = args.first().map(String::as_str) else {
        exit_error(USAGE);
    };
    if command != "server" {
        exit_error(USAGE);
    }
    let mut url = None;
    let mut email = None;
    let mut password = None;
    let mut name = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--url" => url = Some(value_after(args, &mut index, "--url")),
            "--email" => email = Some(value_after(args, &mut index, "--email")),
            "--password" => password = Some(value_after(args, &mut index, "--password")),
            "--name" => name = Some(value_after(args, &mut index, "--name")),
            other => exit_error(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    let non_empty_env = |key: &str| {
        std::env::var(key)
            .ok()
            .filter(|value| !value.trim().is_empty())
    };
    let url = url
        .or_else(|| non_empty_env("XGRASS_SERVER_URL"))
        .unwrap_or_else(|| exit_error("login server requires --url or XGRASS_SERVER_URL"));
    let email = email
        .or_else(|| non_empty_env("XGRASS_LOGIN_EMAIL"))
        .unwrap_or_else(|| exit_error("login server requires --email or XGRASS_LOGIN_EMAIL"));
    let password = password
        .or_else(|| non_empty_env("XGRASS_LOGIN_PASSWORD"))
        .unwrap_or_else(|| exit_error("login server requires --password or XGRASS_LOGIN_PASSWORD"));
    let (store, _lock) = open_cli_store();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|error| exit_error(error));
    match runtime.block_on(crate::sync::login_with_store(
        &store, &url, &email, &password, name,
    )) {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            std::process::exit(0);
        }
        Err(error) => exit_error(error),
    }
}

fn cli_status() -> ! {
    let (store, _lock) = open_cli_store();
    match store.sync_status_view() {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            std::process::exit(0);
        }
        Err(error) => exit_error(error),
    }
}

async fn run_serve(args: &[String], default_key: Option<std::ffi::OsString>) -> ! {
    let options = parse_serve_options(args);
    let ensure_key = options.ensure_key;
    let pipe_shutdown = options.pipe_shutdown || ensure_key;
    let host: RunningHost = match crate::start_host_with_default_key(options, default_key).await {
        Ok(host) => host,
        Err(error) => exit_error(error),
    };
    crate::install_shutdown_signals(&host.state, pipe_shutdown);
    if ensure_key {
        if let Some(ready) = &host.ready {
            match serde_json::to_string(ready) {
                Ok(line) => {
                    // Exactly one handshake line on a private parent pipe.
                    let mut stdout = std::io::stdout().lock();
                    let _ = writeln!(stdout, "{line}");
                    let _ = stdout.flush();
                }
                Err(error) => exit_error(error),
            }
        }
    }
    host.state.shutdown.cancelled().await;
    host.shutdown().await;
    std::process::exit(0);
}

pub fn run() {
    init_tracing();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keys") => cli_keys(&args[1..]),
        Some("enroll") => cli_enroll(&args[1..]),
        Some("login") => cli_login(&args[1..]),
        Some("check-kb-synonyms") => cli_check_kb_synonyms(),
        Some("licenses") => cli_licenses(),
        Some("status") => cli_status(),
        _ => {
            let args = if args.first().is_some_and(|arg| arg == "serve") {
                &args[1..]
            } else {
                &args[..]
            };
            // Remove the bootstrap secret before runtime workers or child processes start.
            let default_key = std::env::var_os("XGRASS_DEFAULT_API_KEY");
            std::env::remove_var("XGRASS_DEFAULT_API_KEY");
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap_or_else(|error| exit_error(error));
            runtime.block_on(run_serve(args, default_key));
        }
    }
}

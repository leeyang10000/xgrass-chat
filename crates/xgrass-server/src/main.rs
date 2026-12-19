use std::net::IpAddr;
use std::path::PathBuf;

use serde_json::json;
use xgrass_server::auth::hash_password;
use xgrass_server::store::ServerStore;
use xgrass_server::{default_data_dir, ServerOptions};

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "xgrass_server=info".into());
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .try_init();
}

fn exit_error(error: impl std::fmt::Display) -> ! {
    eprintln!("xgrass-server: {error}");
    std::process::exit(2);
}

fn value_after(args: &[String], index: &mut usize, flag: &str) -> String {
    *index += 1;
    if *index >= args.len() {
        exit_error(format!("missing value for {flag}"));
    }
    args[*index].clone()
}

fn print_help() {
    println!(
        "xgrass-server [serve] [--port N] [--bind IP] [--data-dir DIR] [--ui-dir DIR] [--tls-cert PEM] [--tls-key PEM]\n\
xgrass-server enroll-code [--ttl-minutes N] [--data-dir DIR]\n\
xgrass-server create-user --email EMAIL --password PASSWORD [--data-dir DIR]"
    );
}

fn parse_serve(args: &[String]) -> ServerOptions {
    let mut options = ServerOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--port" => {
                let value = value_after(args, &mut index, "--port");
                options.port = Some(
                    value
                        .parse::<u16>()
                        .unwrap_or_else(|_| exit_error(format!("invalid --port: {value}"))),
                );
            }
            "--bind" => {
                let value = value_after(args, &mut index, "--bind");
                options.bind = Some(
                    value
                        .parse::<IpAddr>()
                        .unwrap_or_else(|_| exit_error(format!("invalid --bind: {value}"))),
                );
            }
            "--data-dir" => {
                options.data_dir = Some(PathBuf::from(value_after(args, &mut index, "--data-dir")))
            }
            "--ui-dir" => {
                options.ui_dir = Some(PathBuf::from(value_after(args, &mut index, "--ui-dir")))
            }
            "--tls-cert" => {
                options.tls_cert = Some(PathBuf::from(value_after(args, &mut index, "--tls-cert")))
            }
            "--tls-key" => {
                options.tls_key = Some(PathBuf::from(value_after(args, &mut index, "--tls-key")))
            }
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

fn data_dir_from(args: &[String]) -> PathBuf {
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--data-dir" {
            return PathBuf::from(value_after(args, &mut index, "--data-dir"));
        }
        index += 1;
    }
    default_data_dir().unwrap_or_else(|error| exit_error(error))
}

fn cli_enroll_code(args: &[String]) -> ! {
    let mut ttl_minutes: i64 = 30;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--ttl-minutes" => {
                let value = value_after(args, &mut index, "--ttl-minutes");
                ttl_minutes = value
                    .parse::<i64>()
                    .unwrap_or_else(|_| exit_error(format!("invalid --ttl-minutes: {value}")));
            }
            "--data-dir" => {
                let _ = value_after(args, &mut index, "--data-dir");
            }
            other => exit_error(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    if !(1..=24 * 60).contains(&ttl_minutes) {
        exit_error("--ttl-minutes must be between 1 and 1440");
    }
    let dir = data_dir_from(args);
    let store = ServerStore::open(&dir).unwrap_or_else(|error| exit_error(error));
    let (code, expires_at) = store
        .issue_enroll_code(ttl_minutes * 60)
        .unwrap_or_else(|error| exit_error(error));
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "code": code,
            "expires_at": expires_at,
            "one_time": true,
        }))
        .unwrap_or_default()
    );
    std::process::exit(0);
}

fn cli_create_user(args: &[String]) -> ! {
    let mut email = None;
    let mut password = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--email" => email = Some(value_after(args, &mut index, "--email")),
            "--password" => password = Some(value_after(args, &mut index, "--password")),
            "--data-dir" => {
                let _ = value_after(args, &mut index, "--data-dir");
            }
            other => exit_error(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    let email = email.unwrap_or_else(|| exit_error("create-user requires --email"));
    let password = password.unwrap_or_else(|| exit_error("create-user requires --password"));
    let dir = data_dir_from(args);
    let store = ServerStore::open(&dir).unwrap_or_else(|error| exit_error(error));
    let hash = hash_password(&password).unwrap_or_else(|error| exit_error(error));
    match store.create_user(&email, &hash) {
        Ok(user) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "user": user })).unwrap_or_default()
            );
            std::process::exit(0);
        }
        Err(error) => exit_error(error),
    }
}

async fn run_serve(args: &[String]) -> ! {
    let options = parse_serve(args);
    let server = match xgrass_server::start_server(options).await {
        Ok(server) => server,
        Err(error) => exit_error(error),
    };
    let token = server.shutdown.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        token.cancel();
    });
    server.shutdown.cancelled().await;
    server.stop().await;
    std::process::exit(0);
}

fn main() {
    init_tracing();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("enroll-code") => cli_enroll_code(&args[1..]),
        Some("create-user") => cli_create_user(&args[1..]),
        Some("serve") => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap_or_else(|error| exit_error(error));
            runtime.block_on(run_serve(&args[1..]));
        }
        Some("--help") | Some("-h") => {
            print_help();
            std::process::exit(0);
        }
        _ => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap_or_else(|error| exit_error(error));
            runtime.block_on(run_serve(&args));
        }
    }
}

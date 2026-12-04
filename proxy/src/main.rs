//! Starts the VoiceMesh local dev proxy: `voicemesh-proxy [--config FILE] [--listen ADDR]`.
//!
//! Defaults: `local/config.local.json` and `127.0.0.1:8787` (the port that
//! `Trunk.toml` forwards `/api/` to). The configuration can also come from the
//! `VOICEMESH_CONFIG` environment variable. Only loopback addresses are accepted:
//! the proxy is for development and returns keys in clear.

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

use voicemesh_proxy::{ConfigStore, app};

const DEFAULT_CONFIG: &str = "local/config.local.json";
const DEFAULT_LISTEN: &str = "127.0.0.1:8787";

struct Args {
    config: String,
    listen: String,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        config: std::env::var("VOICEMESH_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.to_owned()),
        listen: DEFAULT_LISTEN.to_owned(),
    };
    let mut iter = std::env::args().skip(1);
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--config" => args.config = iter.next().ok_or("--config needs a file")?,
            "--listen" => args.listen = iter.next().ok_or("--listen needs an address")?,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(args)
}

async fn run() -> Result<(), String> {
    let args = parse_args()?;
    let address: SocketAddr = args
        .listen
        .parse()
        .map_err(|error| format!("invalid --listen address: {error}"))?;
    if !address.ip().is_loopback() {
        return Err("the dev proxy only listens on a loopback address (127.0.0.1)".to_owned());
    }
    let store = Arc::new(ConfigStore::load(&args.config)?);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    println!(
        "voicemesh-proxy: http://{address} (dev only), configuration {}",
        store.path().display()
    );
    axum::serve(listener, app(store))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|error| error.to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("voicemesh-proxy: {message}");
            ExitCode::FAILURE
        }
    }
}

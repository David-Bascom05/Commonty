//! `commonty-bucket-box <settings.json>`: serves the public buckets a box is
//! set to (docs/design/buckets.md).

use commonty_accounts::transport::{safe_url, Http};
use commonty_buckets_files::boxserve::{run, Config};
use std::process::ExitCode;

fn start() -> Result<(), String> {
    let path = std::env::args_os().nth(1).ok_or("usage: commonty-bucket-box <settings.json>")?;
    let bytes = std::fs::read(&path).map_err(|e| format!("the settings: {e}"))?;
    let config: Config = serde_json::from_slice(&bytes).map_err(|e| format!("the settings: {e}"))?;
    safe_url(&config.users_url)?;
    let users = Box::new(Http::new(&config.users_url));
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(config.listen).await.map_err(|e| e.to_string())?;
        run(config, users, listener).await
    })
}

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

//! `commonty-links-door <settings.json>`: what a box answers whoever opens a
//! link (docs/design/links.md).

use commonty_accounts::transport::{safe_url, Http};
use commonty_links_boxes::serving::{run, Config};
use std::process::ExitCode;

fn start() -> Result<(), String> {
    let path = std::env::args_os().nth(1).ok_or("usage: commonty-links-door <settings.json>")?;
    let bytes = std::fs::read(&path).map_err(|e| format!("the settings: {e}"))?;
    let config: Config = serde_json::from_slice(&bytes).map_err(|e| format!("the settings: {e}"))?;
    safe_url(&config.users_url)?;
    let users = Box::new(Http::new(&config.users_url));
    // threads for the disk and the boxes: well under what the unit allows
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).max_blocking_threads(128).enable_all().build().map_err(|e| e.to_string())?;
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

//! `commonty-site-box <settings.json>`: serves the members' sites this box
//! holds (docs/design/sites.md).
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let read = || -> Result<commonty_sites_box::shown::Config, String> {
        let path = std::env::args_os().nth(1).ok_or("usage: commonty-site-box <settings.json>")?;
        serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    };
    let served = match read() {
        Ok(c) => commonty_sites_box::shown::run(c).await,
        Err(e) => Err(format!("the settings: {e}")),
    };
    if let Err(e) = served {
        eprintln!("commonty-site-box: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

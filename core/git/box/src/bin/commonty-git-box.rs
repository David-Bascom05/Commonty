// The box's git service: `commonty-git-box serve`, configured by the JSON
// file COMMONTY_GIT_BOX_CONFIG names (os/services/git). `scan` looks once.
use commonty_git_box::scan::{Scanner, Shared};
use commonty_git_box::Config;
use std::process::ExitCode;
use std::sync::Arc;

fn config() -> Result<Config, String> {
    let path = std::env::var("COMMONTY_GIT_BOX_CONFIG").unwrap_or_else(|_| "/etc/commonty-git/box.json".into());
    let b = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_slice(&b).map_err(|e| format!("{path}: {e}"))
}

fn run(what: &str) -> Result<(), String> {
    let cfg = config()?;
    std::fs::create_dir_all(&cfg.state).map_err(|e| e.to_string())?;
    let shared = Arc::new(Shared::new(&cfg.state, &cfg.public_url).with_site(cfg.site.clone()));
    match what {
        "scan" => {
            let mut s = Scanner::new(&cfg.data, shared.clone(), cfg.names()?).map_err(|e| e.to_string())?;
            s.scan();
            let served = shared.served.read().unwrap_or_else(|e| e.into_inner());
            for (u, r) in served.repos.keys() {
                println!("{u}/{r}");
            }
            Ok(())
        }
        "serve" => {
            let (c2, s2) = (cfg.clone(), shared.clone());
            // the names source is made on the scanning thread, which keeps it
            std::thread::spawn(move || {
                let names = match c2.names() {
                    Ok(n) => n,
                    Err(e) => {
                        eprintln!("commonty-git-box: {e}");
                        std::process::exit(1);
                    }
                };
                let mut s = match Scanner::new(&c2.data, s2, names) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("commonty-git-box: {e}");
                        std::process::exit(1);
                    }
                };
                loop {
                    s.scan();
                    std::thread::sleep(std::time::Duration::from_secs(c2.every.max(1)));
                }
            });
            let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
            rt.block_on(async move {
                let l = tokio::net::TcpListener::bind(&cfg.listen).await.map_err(|e| format!("{}: {e}", cfg.listen))?;
                axum::serve(l, commonty_git_box::http::router(shared)).await.map_err(|e| e.to_string())
            })
        }
        _ => Err("commonty-git-box serve | scan".into()),
    }
}

fn main() -> ExitCode {
    let what = std::env::args().nth(1).unwrap_or_default();
    match run(&what) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("commonty-git-box: {e}");
            ExitCode::FAILURE
        }
    }
}

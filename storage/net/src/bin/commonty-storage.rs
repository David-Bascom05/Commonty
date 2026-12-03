use commonty_storage::boxes::PieceStore;
use commonty_storage::cli::main_with;
use commonty_storage::keys::Keys;
use commonty_storage_net::arbiter::Worker;
use commonty_storage_net::config::{owner_signer, place_id};
use commonty_storage_net::remote::{parse_spec, Nearest, RemoteStore};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

// `commonty-storage fleet status|check --worker <url> [--count n]`: what the
// storage Worker knows, asked with the owner's key
fn fleet(args: &[String]) -> Result<(), String> {
    let mut worker = None;
    let mut count = 3u64;
    let mut dir = std::env::var_os("COMMONTY_STORAGE_DIR").map(PathBuf::from);
    let mut it = args.iter().skip(1);
    let what = it.next().cloned().unwrap_or_default();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--worker" => worker = Some(value()?),
            "--count" => count = value()?.parse().map_err(|_| "--count is a number")?,
            "--dir" => dir = Some(PathBuf::from(value()?)),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    let dir = dir.unwrap_or_else(|| {
        PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join(".local/share/commonty-storage")
    });
    let master: [u8; 32] = std::fs::read(dir.join("key"))
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .try_into()
        .map_err(|_| "bad key file".to_string())?;
    let w = Worker::new(
        &worker.ok_or("--worker <url>")?,
        owner_signer(&Keys::from_master(master)),
    );
    let out = match what.as_str() {
        "status" => w.call("status", serde_json::json!({}))?,
        "check" => w.call("check", serde_json::json!({ "count": count }))?,
        _ => return Err("fleet status|check --worker <url>".into()),
    };
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    Ok(())
}

// The owner's command: boxes may be directories or, written
// "net:<box key>?direct=<url>&relay=<url>", boxes on the network.
fn main() -> ExitCode {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("fleet") {
        return match fleet(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("commonty-storage: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let nearest = Arc::new(Nearest::default());
    let ranker = nearest.clone();
    main_with(
        &move |spec: &str, keys: &Keys| {
            let (key, routes) = parse_spec(spec)?;
            let place = place_id(&key);
            let remote = RemoteStore::new(key, owner_signer(keys), routes);
            let store: Arc<dyn PieceStore> = Arc::new(nearest.track(place, remote));
            Some(Ok((place, store)))
        },
        Some(ranker),
    )
}

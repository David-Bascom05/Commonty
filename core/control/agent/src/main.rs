fn now() -> Result<u64, String> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|e| e.to_string())
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = if args.len() == 5 {
        v2runtime::run(&args)
    } else if args.len() == 3 && args[1] == "public" {
        // the box's public key, which an admin pins it by
        std::fs::read_to_string(&args[2])
            .map_err(|e| e.to_string())
            .and_then(|s| commonty_control_worker::authority::key(s.trim()))
            .map(|seed| println!("{}", hex::encode(ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().to_bytes())))
    } else {
        Err("usage: commonty-control-agent run|init CONFIG JOURNAL KEY_FILE | public KEY_FILE".into())
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

mod enrollment;
mod v2runtime;

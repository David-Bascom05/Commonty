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
    } else {
        Err("usage: commonty-control-agent run|init|pair-console CONFIG JOURNAL KEY_FILE".into())
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

mod enrollment;
mod v2runtime;

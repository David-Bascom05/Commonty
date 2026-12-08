fn now() -> Result<u64, String> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|e| e.to_string())
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = if args.len() == 5 && args[1] == "public-run" {
        // one public job from the controller, without the plan's connection:
        // CONFIG KEY_FILE RELEASE (tests/ci/public-ci-vm)
        public_run(&args[2], &args[3], &args[4])
    } else if args.len() == 5 {
        v2runtime::run(&args)
    } else if args.len() == 4 && args[1] == "private-run" {
        // one private job from a notice, without the controller: what the
        // agent does with a notice it took (tests and recovery)
        private_run(&args[2], &args[3])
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
mod jobs;

/// The installed CI executor, called as root with JSON on stdin
pub struct Installed(pub String);
impl commonty_control_agent::private::Executor for Installed {
    fn call(&mut self, command: &str, input: &[u8]) -> Result<serde_json::Value, String> {
        use std::io::{Read, Write};
        let mut child = std::process::Command::new(&self.0)
            .arg(command)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        child.stdin.take().ok_or("executor stdin")?.write_all(input).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        child.stdout.take().ok_or("executor stdout")?.take(64 << 20).read_to_end(&mut out).map_err(|e| e.to_string())?;
        if !child.wait().map_err(|e| e.to_string())?.success() {
            return Err(format!("executor {command} failed"));
        }
        serde_json::from_slice(&out).map_err(|e| e.to_string())
    }
}

fn private_run(notice: &str, store: &str) -> Result<(), String> {
    use commonty_control_agent::private;
    let notice: commonty_control_worker::jobs::JobNotice =
        serde_json::from_slice(&std::fs::read(notice).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let space: [u8; 32] = hex::decode(&notice.space).ok().and_then(|v| v.try_into().ok()).ok_or("space encoding")?;
    let dir = commonty_storage::boxes::DirStore::create(std::path::Path::new(store)).map_err(|e| e.to_string())?;
    let scoped = commonty_storage::boxes::Scoped::new(std::sync::Arc::new(dir), &space);
    let mut exec = Installed(std::env::var("COMMONTY_CI_EXECUTOR").unwrap_or_else(|_| "/run/current-system/sw/bin/commonty-ci-executor".into()));
    let running = private::start(&notice, &scoped, &mut exec, None)?;
    for _ in 0..720 {
        if let Some(report) = private::poll(&running, &scoped, &mut exec)? {
            println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    Err("the job did not end within an hour".into())
}
mod v2runtime;

fn public_run(config: &str, key: &str, release: &str) -> Result<(), String> {
    let config: commonty_control_agent::v2::Config =
        serde_json::from_slice(&std::fs::read(config).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let seed = std::fs::read_to_string(key)
        .map_err(|e| e.to_string())
        .and_then(|s| commonty_control_worker::authority::key(s.trim()))?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    let report = jobs::public_run(&config, &key, release)?;
    println!("{}", serde_json::to_string(&report).map_err(|e| e.to_string())?);
    Ok(())
}

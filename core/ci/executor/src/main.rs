use commonty_ci_executor::{adapter, engine, guest};
use std::{
    io::{Read, Write},
    path::Path,
    process::ExitCode,
};

fn run() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [command] if command == "reconcile" => {
            let config: adapter::Config =
                adapter::read_json(Path::new("/etc/commonty-ci/config.json"))?;
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take((commonty_ci_client::MAX_MANIFEST + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() > commonty_ci_client::MAX_MANIFEST {
                return Err("oversized CI reconcile request".into());
            }
            let request: adapter::Request =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let reply = adapter::reconcile(&config, &request)?;
            serde_json::to_writer(std::io::stdout().lock(), &reply).map_err(|e| e.to_string())?;
            println!();
            Ok(())
        }
        #[cfg(unix)]
        [command, id] if command == "run-attempt" => {
            let config: adapter::Config =
                adapter::read_json(Path::new("/etc/commonty-ci/config.json"))?;
            let credentials = std::env::var_os("CREDENTIALS_DIRECTORY")
                .ok_or("attempt service credentials missing")?;
            let runtime = std::env::var_os("RUNTIME_DIRECTORY")
                .ok_or("attempt service runtime directory missing")?;
            commonty_ci_executor::host::run(
                &config,
                id,
                Path::new(&credentials),
                Path::new(&runtime),
            )
        }
        [command] if command == "guest" => {
            let tools: engine::Tools =
                adapter::read_json(Path::new("/etc/commonty-ci/guest.json"))?;
            let request: guest::Request = adapter::read_json(Path::new(
                "/sys/firmware/qemu_fw_cfg/by_name/opt/commonty/ci-request/raw",
            ))?;
            let wire = std::fs::OpenOptions::new()
                .write(true)
                .open("/dev/virtio-ports/org.commonty.ci.result")
                .map_err(|e| e.to_string())?;
            guest::execute(
                &request,
                &tools,
                Path::new("/dev/vdb"),
                Path::new("/var/lib/commonty-ci"),
                wire,
            )
        }
        [command] if command == "collect-artifacts" => {
            let tools: engine::Tools =
                adapter::read_json(Path::new("/etc/commonty-ci/guest.json"))?;
            guest::collect_artifacts(&tools, &std::env::current_dir().map_err(|e| e.to_string())?)
        }
        _ => Err(
            "usage: commonty-ci-executor reconcile | run-attempt ID | guest | collect-artifacts"
                .into(),
        ),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr().lock(), "commonty-ci: {error}");
            ExitCode::FAILURE
        }
    }
}

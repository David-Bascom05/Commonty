use commonty_ci_executor::{adapter, engine, guest};
use std::{
    io::{Read, Write},
    path::Path,
    process::ExitCode,
};

fn run() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        // the guest protocol this host speaks: images of another are not used
        [command] if command == "guest-protocol" => {
            println!("{}", commonty_ci_executor::GUEST_PROTOCOL);
            Ok(())
        }
        #[cfg(unix)]
        [command]
            if matches!(
                command.as_str(),
                "transport-init" | "transport-info" | "secure-stage" | "blob-store" | "blob-read" | "local-store" | "local-read" | "local-bundle"
            ) =>
        {
            let config = adapter::load_config(Path::new("/etc/commonty-ci/config.json"))?;
            use commonty_ci_executor::transport;
            let result = if command == "transport-init" {
                transport::initialize(&config)?;
                serde_json::to_value(transport::info(&config)?).map_err(|e| e.to_string())?
            } else if command == "transport-info" {
                serde_json::to_value(transport::info(&config)?).map_err(|e| e.to_string())?
            } else {
                let mut bytes = zeroize::Zeroizing::new(Vec::new());
                std::io::stdin()
                    .lock()
                    .take((commonty_ci_client::transport::MAX_DELIVERY + 1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() > commonty_ci_client::transport::MAX_DELIVERY {
                    return Err("oversized CI transport command".into());
                }
                let now = commonty_ci_executor::host::now()?;
                match command.as_str() {
                    "secure-stage" => serde_json::to_value(transport::stage(&config, &bytes, now)?),
                    "blob-store" => serde_json::to_value(transport::store(
                        &config,
                        &serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
                        now,
                    )?),
                    "blob-read" => serde_json::to_value(transport::read(
                        &config,
                        &serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
                        now,
                    )?),
                    // the box's own agent (root): private jobs from storage
                    "local-store" => serde_json::to_value(transport::store_local(
                        &config,
                        &serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
                        now,
                    )?),
                    // a public job's source, bundled by the agent
                    "local-bundle" => serde_json::to_value(transport::local_bundle(
                        &config,
                        &serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
                        now,
                    )?),
                    "local-read" => serde_json::to_value(transport::read_local(
                        &config,
                        &serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
                        now,
                    )?),
                    _ => unreachable!(),
                }
                .map_err(|e| e.to_string())?
            };
            serde_json::to_writer(std::io::stdout().lock(), &result).map_err(|e| e.to_string())?;
            println!();
            Ok(())
        }
        [command] if matches!(command.as_str(), "busy" | "drain" | "resume") => {
            let config = adapter::load_config(Path::new("/etc/commonty-ci/config.json"))?;
            let drain = match command.as_str() {
                "drain" => Some(true),
                "resume" => Some(false),
                _ => None,
            };
            let reply = adapter::busy(&config, drain)?;
            serde_json::to_writer(std::io::stdout().lock(), &reply).map_err(|e| e.to_string())?;
            println!();
            Ok(())
        }
        [command] if command == "reconcile" => {
            let config = adapter::load_config(Path::new("/etc/commonty-ci/config.json"))?;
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
            let config = adapter::load_config(Path::new("/etc/commonty-ci/config.json"))?;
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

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
                let mut info = serde_json::to_value(transport::info(&config)?).map_err(|e| e.to_string())?;
                // the most the box's owner gives one job, published beside
                // the signed record so a sender asks for no more
                info["limits"] = serde_json::json!(commonty_ci_workflow::images::Size {
                    cpu_millis: config.installed.maximum_cpu_millis,
                    memory_bytes: config.installed.maximum_memory_bytes,
                    scratch_bytes: config.installed.maximum_scratch_bytes,
                });
                // and all of them together: the machine, less what the host keeps
                info["capacity"] = serde_json::json!(commonty_ci_executor::transport::capacity(
                    std::thread::available_parallelism().map_or(1, |n| n.get() as u64),
                    &std::fs::read_to_string("/proc/meminfo").unwrap_or_default(),
                    config.jobs_at_once,
                ));
                info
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
        [command, id, scratch] if command == "attempt-disk-create" => {
            let config = adapter::load_config(Path::new("/etc/commonty-ci/config.json"))?;
            commonty_ci_executor::disks::create(&config, id, scratch.parse().map_err(|_| "invalid scratch")?)
        }
        #[cfg(unix)]
        [command, id] if command == "attempt-disk-destroy" => {
            let config = adapter::load_config(Path::new("/etc/commonty-ci/config.json"))?;
            commonty_ci_executor::disks::destroy(&config, id)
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
        #[cfg(windows)]
        [command] if command == "guest" => {
            // a Windows guest: its request, source and output on raw disks
            // (vm.rs, launch_windows), the work under ProgramData
            let root = Path::new(r"C:\ProgramData\Commonty\ci");
            let tools: engine::Tools = adapter::read_json(&root.join("guest.json"))?;
            let disks = guest::windows::Disks::find()?;
            let request: guest::Request =
                serde_json::from_slice(&disks.request.read_all()?).map_err(|e| e.to_string())?;
            let work = root.join("work");
            std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
            disks.output.mark("request read; copying the source");
            let source = work.join("source.raw");
            disks.source.copy_into(&source)?;
            let mut wire = disks.output.writer()?;
            disks.output.mark("checking out the source");
            let result = guest::execute(&request, &tools, &source, &work, &mut wire, &mut |stage| disks.output.mark(stage))
                .and_then(|_| {
                    disks.output.mark("writing the result");
                    wire.finish().map_err(|e| e.to_string())
                });
            if result.is_ok() {
                disks.output.mark("result written; powering off");
            }
            if let Err(error) = &result {
                // the host reads why, where the output would have been
                let mut wire = disks.output.writer()?;
                use std::io::Write;
                let message = error.as_bytes();
                let _ = wire.write_all(b"CMTCIERR")
                    .and_then(|_| wire.write_all(&(message.len() as u32).to_le_bytes()))
                    .and_then(|_| wire.write_all(message));
                let _ = wire.finish();
            }
            result
        }
        #[cfg(not(windows))]
        [command] if command == "guest" => {
            let tools: engine::Tools =
                adapter::read_json(Path::new("/etc/commonty-ci/guest.json"))?;
            // on Cloud Hypervisor: the request on a disk, the result on vsock;
            // on QEMU: fw_cfg and a virtio-serial port
            use commonty_ci_executor::guest::cloud_hypervisor as ch;
            let (request, wire, source): (guest::Request, std::fs::File, std::path::PathBuf) = if ch::request_disk().exists() {
                let disk = std::fs::File::open(ch::request_disk()).map_err(|e| e.to_string())?;
                let request = serde_json::from_slice(&ch::read_request(disk, 64 << 20)?).map_err(|e| e.to_string())?;
                (request, ch::result_channel()?, ch::source_disk())
            } else {
                let request = adapter::read_json(Path::new(
                    "/sys/firmware/qemu_fw_cfg/by_name/opt/commonty/ci-request/raw",
                ))?;
                let wire = std::fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/virtio-ports/org.commonty.ci.result")
                    .map_err(|e| e.to_string())?;
                (request, wire, "/dev/vdb".into())
            };
            guest::execute(
                &request,
                &tools,
                &source,
                Path::new("/var/lib/commonty-ci"),
                wire,
                &mut |_| {},
            )
        }
        // the Windows guest's engine, started as the runner account
        [command, engine, arguments @ ..] if command == "run-as" => {
            let root = Path::new(r"C:\ProgramData\Commonty\ci");
            let tools: engine::Tools = adapter::read_json(&root.join("guest.json"))?;
            let workspace = std::env::current_dir().map_err(|e| e.to_string())?;
            let derived = workspace.parent().ok_or("workspace parent")?.join("execution.yml");
            let mut readable = vec![root.join("guest.json"), root.join("bin")];
            if derived.exists() {
                readable.push(derived);
            }
            let readable: Vec<&Path> = readable.iter().map(|p| p.as_path()).collect();
            // only the installed engine, never a program named by the caller
            if Path::new(engine) != tools.engine.as_path() {
                return Err("run-as starts the installed engine only".into());
            }
            let code = commonty_ci_executor::runas::run(Path::new(engine), arguments, &readable)?;
            std::process::exit(code)
        }
        [command] if command == "collect-artifacts" => {
            let config = if cfg!(windows) {
                r"C:\ProgramData\Commonty\ci\guest.json"
            } else {
                "/etc/commonty-ci/guest.json"
            };
            let tools: engine::Tools = adapter::read_json(Path::new(config))?;
            guest::collect_artifacts(&tools, &std::env::current_dir().map_err(|e| e.to_string())?)
        }
        [command] if command == "collect-report" => {
            let config = if cfg!(windows) {
                r"C:\ProgramData\Commonty\ci\guest.json"
            } else {
                "/etc/commonty-ci/guest.json"
            };
            let tools: engine::Tools = adapter::read_json(Path::new(config))?;
            guest::collect_report(&tools.artifacts)
        }
        _ => Err(
            "usage: commonty-ci-executor reconcile | run-attempt ID | guest | collect-artifacts | collect-report"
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

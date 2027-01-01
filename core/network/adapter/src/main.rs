//! The service that makes the private networks' adapters on Windows
//! (docs/design/network-windows.md), started by Windows as the system.
//! commonty-network-setup.exe puts it where only administrators change it.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["service"] => service::run(),
        // by the set-up, before it takes this program away
        ["clean"] => service::clean(),
        _ => Err("commonty-network-adapter service | clean".into()),
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("commonty-network-adapter is for Windows");
    std::process::exit(1);
}

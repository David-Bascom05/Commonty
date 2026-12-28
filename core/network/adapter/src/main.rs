//! The service that makes the private networks' adapters on Windows, and its
//! own set-up and removal (docs/design/network-windows.md). It takes one word
//! and at most one account, and nothing else.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use service::setup;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        // by Windows, as the system
        ["service"] => service::run(),
        // by a person who allowed it, as administrator
        ["install", who] => setup::install(who),
        ["remove", who] => setup::remove(Some(who)),
        // by the installer for the whole computer, which has the rights
        ["remove-all"] => setup::remove(None),
        // by the uninstaller of one person's app, which has none: Windows asks
        ["ask-remove"] => commonty_adapter::ask::remove(),
        _ => Err("commonty-network-adapter install <account> | remove <account> | remove-all | ask-remove".into()),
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

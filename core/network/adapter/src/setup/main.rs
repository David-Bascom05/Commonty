//! Sets the networks' service up, and takes it away: the one program that
//! Windows asks an administrator about. It takes one word and at most one
//! account. The service is in this program itself, so nothing that is run
//! later is read from the person's folder after the administrator's yes
//! but the driver, which must have its pinned fingerprint.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod setup;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        // by a person whom an administrator allowed it
        ["install", who] => setup::install(who),
        ["remove", who] => setup::remove(Some(who)),
        // by the installer for the whole computer, which has the rights
        ["remove-all"] => setup::remove(None),
        // by the uninstaller of one person's app, which has none: Windows asks
        ["ask-remove"] => commonty_adapter::ask::remove(),
        _ => Err("commonty-network-setup install <account> | remove <account> | remove-all | ask-remove".into()),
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
    eprintln!("commonty-network-setup is for Windows");
    std::process::exit(1);
}

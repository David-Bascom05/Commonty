mod approve;
mod enrol;
mod install;
mod machine;
mod secrets;
mod ssh;
mod unlock;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "commonty",
    about = "Run a Commonty fleet from the admin's machine"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Say whether a machine booted from the installer can be a box
    Probe(ssh::Target),
    /// Erase the named disks of that machine and install a box on them
    Install(install::Install),
    /// After a new box's first boot: fetch its key for the unlock service, and
    /// its new recovery copy
    Enrol(enrol::Enrol),
    /// Open a box's recovery copy and print the disk key to type at it
    Recover(enrol::Recover),
    /// Who can open each box's secrets
    #[command(subcommand)]
    Secrets(secrets::Secrets),
    /// Run the unlock service: its boxes, approvals and deployment
    #[command(subcommand)]
    Unlock(unlock::Unlock),
    /// Say what was built, for the admin to compare and sign
    Manifest(approve::Manifest),
    /// Check that the builds agree, show what changed, and sign a release
    Approve(approve::Approve),
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Probe(target) => {
            let machine = machine::probe(&target)?;
            print!("{}", machine.report());
            Ok(())
        }
        Command::Install(args) => install::run(&args),
        Command::Enrol(args) => enrol::run(&args),
        Command::Recover(args) => enrol::recover(&args),
        Command::Secrets(command) => secrets::run(&command),
        Command::Unlock(command) => unlock::run(&command),
        Command::Manifest(args) => approve::manifest(&args),
        Command::Approve(args) => approve::approve(&args),
    }
}

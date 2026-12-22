mod fleet;
mod install;
mod releases;

use clap::{Parser, Subcommand};
use fleet::{account, alerts, crash, secrets, storage, tunnel, unlock, update};
use install::{enrol, finish, machine, ssh, stick};
use releases::{approve, checks, map, publish};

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
    /// Write the installer to a USB stick, with a ticket the install knows
    Stick(stick::Stick),
    /// Say whether a machine booted from the installer can be a box
    Probe(ssh::Target),
    /// Erase a new machine's disk and make it a box: find it, install, enrol,
    /// restart to prove it, and commit its files
    Install(install::Install),
    /// Carry on from an install that was interrupted after installing
    Finish(finish::Finish),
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
    /// The way in to a box from outside the house
    #[command(subcommand)]
    Tunnel(tunnel::Tunnel),
    /// Log in to a box from anywhere, through its tunnel
    Ssh(tunnel::Ssh),
    /// Have a box take the newest release now, restarting outside its window
    /// if the release needs it, and follow it until it is back up
    Update(update::Update),
    /// The service that emails when a box is unwell or silent
    #[command(subcommand)]
    Alerts(alerts::Alerts),
    /// Crash reports the app's users chose to send (admins only)
    #[command(subcommand)]
    Crash(crash::Crash),
    /// Accounts: the fleet owner's, invites, and who has one
    #[command(subcommand)]
    Account(account::Account),
    /// The storage service: relay, repair leases and spot checks
    #[command(subcommand)]
    Storage(storage::Storage),
    /// Build every box from this commit, sign the release and publish it
    Release(publish::Publish),
    /// The fleet's public files (the map): Protomaps' planet and the glyphs,
    /// signed and put in the release the boxes fetch them from
    Map(map::Map),
    /// Withdraw the current release and immediately restore previously signed software
    Rollback(publish::Rollback),
    /// Say what was built, for the admin to compare and sign
    Manifest(approve::Manifest),
    /// Check that the builds agree, show what changed, and sign a release
    Approve(approve::Approve),
    /// Say whether GitHub passed every required check on a commit
    Checks(checks::Checks),
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Account(command) => account::run(&command),
        Command::Alerts(command) => alerts::run(&command),
        Command::Crash(command) => crash::run(&command),
        Command::Storage(command) => storage::run(&command),
        Command::Tunnel(command) => tunnel::run(&command),
        Command::Ssh(args) => tunnel::ssh(&args),
        Command::Update(args) => update::run(&args),
        Command::Release(args) => publish::run(&args),
        Command::Rollback(args) => publish::rollback(&args),
        Command::Map(args) => map::run(&args),
        Command::Stick(args) => stick::run(&args),
        Command::Finish(args) => finish::run(&args),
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
        Command::Checks(args) => checks::run(&args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_requires_a_signed_target_key_and_compatibility_acknowledgement() {
        let args = [
            "commonty",
            "rollback",
            "--target",
            "/tmp/release",
            "--key",
            "/tmp/key",
        ];
        assert!(Cli::try_parse_from(args).is_err());
        assert!(matches!(
            Cli::try_parse_from(args.into_iter().chain(["--compatible", "--no-upload"]))
                .unwrap()
                .command,
            Command::Rollback(_)
        ));
    }
}

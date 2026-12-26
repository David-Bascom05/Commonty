//! On a box: take the newest signed release, put it on trial, and keep it only
//! if the box is healthy under it (docs/design/os.md, Releases and Bad
//! releases).
//!
//! A release that leaves the kernel and early boot alone is switched to
//! without becoming what the box boots: a hang or restart during the trial
//! lands on the old one. One that changes them is installed with a limited
//! number of boot tries, and the boot loader goes back by itself when they
//! run out.
use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use commonty::admission;
use commonty::health::{self, Network};
use commonty::release::{self, Release, System};
use commonty::restart::{self, Board, Due};
use commonty::rollout;
use commonty::update::{self, Plan, State, Trial};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const PROFILE: &str = "/nix/var/nix/profiles/system";

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Step,
    /// This box's name
    #[arg(long)]
    name: String,
    /// Where releases are published: <source>/release.json and .sig, or,
    /// for an address ending in /releases, where its index names
    #[arg(long = "source", required = true)]
    sources: Vec<String>,
    /// Binary caches the systems come from. A source's own address stands
    /// for the files of the release taken from it
    #[arg(long = "cache", required = true)]
    caches: Vec<String>,
    /// The release keys, as `ssh-keygen -Y verify` reads them
    #[arg(long)]
    signers: PathBuf,
    #[arg(long, default_value = "/var/lib/commonty/update")]
    state: PathBuf,
    /// Seconds a release has to become healthy
    #[arg(long, default_value_t = 600)]
    deadline: u64,
    /// The hours, in the zone TZ names, in which the box may restart itself, as
    /// 3-5. Any, if unset
    #[arg(long)]
    window: Option<String>,
    /// Take a release now, whatever the window says: the admin asked for it
    /// (`commonty update`). A restart it needs is said ahead (`notice`);
    /// nothing else is skipped
    #[arg(long)]
    now: bool,
    /// Restart without saying so ahead (`commonty update --at-once`)
    #[arg(long, requires = "now")]
    at_once: bool,
    /// Seconds ahead that a restart is said, for those using the box
    #[arg(long, default_value_t = restart::NOTICE)]
    notice: u64,
    /// Where the time of the next restart is said
    #[arg(long, default_value = "/run")]
    board: PathBuf,
    /// A command that must succeed before a restart: that the disks can be
    /// opened again
    #[arg(long)]
    before_restart: Option<String>,
    /// How to ask the alerts service whether this box's wave of a release's
    /// rollout has started: a command given the signed release and its
    /// signature (os/base/updates/ask.sh). Unset: no box waits
    #[arg(long)]
    rollout: Option<String>,
    /// Do not restart to prove a release that was switched to boots (tests)
    #[arg(long)]
    no_boot_proof: bool,
    /// Seconds to wait before each new try after a signature that does not
    /// check out (a cache serving a new file beside an old signature).
    /// release::SIGNATURE_RETRIES when none is given
    #[arg(long = "signature-retry")]
    signature_retries: Vec<u64>,
    /// The tunnel's readiness address, where the box has a tunnel: it must be
    /// running, and connected if it was before the release
    #[arg(long)]
    tunnel: Option<String>,
    /// What a release needs beyond its signature: the release log, build
    /// provenance for CI's (shared/admission.rs). Unset: nothing more
    #[arg(long)]
    admission: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Step {
    /// Look for a newer release and try it
    Update,
    /// At boot: if this boot is a release's trial, prove it or restart
    BootCheck,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    fs::create_dir_all(&cli.state)?;
    match cli.command {
        Step::Update => update(&cli),
        Step::BootCheck => boot_check(&cli),
    }
}

/// Look for a release; a restart said earlier that is not needed any more is
/// taken back
fn update(cli: &Cli) -> Result<()> {
    let coming = Cell::new(false);
    look(cli, &coming)?;
    if !coming.get() {
        Board::new(&cli.board).unsay()?;
    }
    Ok(())
}

fn look(cli: &Cli, coming: &Cell<bool>) -> Result<()> {
    let mut state = State::load(&cli.state)?;
    let mut running = current()?;
    if let Some(trial) = state.trial.clone() {
        if trial.restart && running == trial.system {
            if boot_check_died() {
                return restart_unproved(trial.counter);
            }
            println!("release {} is on trial from boot", trial.counter);
            return Ok(());
        }
        // a switched release is made what the box boots only once healthy:
        // one that is, and not yet said to be kept, stopped part way. One
        // tried by a restart is made that before it has ever run
        if !trial.restart && fs::canonicalize(PROFILE)?.to_string_lossy() == trial.system {
            // its boot entry may not have been written, and the revert timer
            // may have taken the box off it
            make_default(&trial.system)?;
            let _ = run("systemctl", &["stop", "commonty-revert.timer"]);
            if current()? != trial.system {
                switch(&trial.system, "test")?;
            }
            running = current()?;
            keep(cli, &mut state, &trial);
            state.save(&cli.state)?;
        } else {
            // a trial nothing is running any more: the box restarted out of it
            state.gave_up(&trial);
            state.save(&cli.state)?;
            go_back(&trial)?;
        }
    }

    match take_newest(cli, &mut state, &running, coming)? {
        Taken::Nothing => {}
        Taken::Restarting => return Ok(()),
        // asked for now: booting it is part of taking it
        Taken::Switched if cli.now => {}
        Taken::Switched => return Ok(()),
    }
    boot_tonight(cli, &mut state, &current()?, coming)
}

enum Taken {
    Nothing,
    /// on trial, through a restart that has begun
    Restarting,
    /// switched to and kept
    Switched,
}

/// Try the newest release, if there is one to try now
fn take_newest(
    cli: &Cli,
    state: &mut State,
    running: &str,
    coming: &Cell<bool>,
) -> Result<Taken> {
    let Some((release, place)) = newest(cli, state.newest_counter())? else {
        println!("no release can be had from any source");
        return Ok(Taken::Nothing);
    };
    let Some(system) = release.boxes.get(&cli.name) else {
        println!("release {} has nothing for this box", release.counter);
        return Ok(Taken::Nothing);
    };
    if let Some(rollback) = &release.rollback {
        let same_signers = system.release_signers.as_deref()
            == Some(release::signers_digest(&fs::read(&cli.signers)?).as_str());
        if !commonty_updates_core::rollback_allowed(
            rollback.target,
            rollback.withdrawn,
            release.counter,
            release.urgent,
            system.update_state_protocol == Some(release::UPDATE_STATE_PROTOCOL),
            same_signers,
        ) {
            bail!("rollback cannot change this box's release-signing trust; use a new forward release");
        }
    }
    match state.plan(release.counter) {
        Plan::Try => {}
        Plan::Old => {
            // asked by the admin: say what it saw, so `commonty update` can
            // tell a box that saw an older index from one that is up to date
            if cli.now {
                println!("no newer release: the newest it found is release {}", release.counter);
            }
            return Ok(Taken::Nothing);
        }
        Plan::Failed => {
            println!("release {} failed here before", release.counter);
            return Ok(Taken::Nothing);
        }
    }
    state.authorize(release.counter);
    if let Some(rollback) = &release.rollback {
        state.withdraw(release.counter, rollback);
        println!(
            "release {} withdraws {} and restores software from {}",
            release.counter, rollback.withdrawn, rollback.target
        );
    }
    state.save(&cli.state)?;
    if system.system == running {
        state.counter = Some(release.counter);
        state.save(&cli.state)?;
        return Ok(Taken::Nothing);
    }
    // never half way through an install when the battery gives out: the next
    // look after the mains is back takes it
    if commonty_power::on_battery(Path::new("/sys/class/power_supply")).is_some() {
        println!("release {} waits: this box is running on battery", release.counter);
        return Ok(Taken::Nothing);
    }
    println!("release {}: downloading", release.counter);
    fetch(cli, system, &place)?;
    // A rollback boots the selected system, even if the kernel is unchanged:
    // it must not get stuck waiting for tonight after a switch.
    let restart = release.rollback.is_some()
        || update::needs_restart(Path::new("/run/booted-system"), Path::new(&system.system))?;
    // asked last, when nothing else holds it: before a restart is said and
    // again before it is done, not all day
    let may = || release.rollback.is_some() || may_start(cli, &release);
    let go = if restart {
        // a release taken back does not wait for the window
        let asked = cli.now || release.rollback.is_some();
        may_restart(cli, asked, release.counter, coming, may)?
    } else {
        may()
    };
    if !go {
        return Ok(Taken::Nothing);
    }
    let before = health::Before {
        failed: health::failed_units()?,
        network: Network::Reached,
        tunnel: cli.tunnel.as_deref().map(health::tunnel_ready),
    };
    let trial = Trial {
        counter: release.counter,
        system: system.system.clone(),
        previous: running.to_string(),
        restart,
        created: release.created,
        before,
        base: Some(place.base.clone()),
    };

    if restart {
        if let Some(command) = &cli.before_restart {
            run("sh", &["-c", command])
                .context("the disks might not open again: not restarting")?;
        }
        state.trial = Some(trial);
        state.save(&cli.state)?;
        make_default(&system.system)?;
        println!("release {}: restarting into it", release.counter);
        run("systemctl", &["reboot"])?;
        return Ok(Taken::Restarting);
    }

    // if this program dies in the middle, the old system comes back anyway
    let revert = format!("{running}/bin/switch-to-configuration");
    run(
        "systemd-run",
        &[
            "--unit=commonty-revert",
            "--collect",
            &format!("--on-active={}s", cli.deadline + 120),
            &revert,
            "test",
        ],
    )?;
    state.trial = Some(trial.clone());
    state.save(&cli.state)?;
    println!("release {}: switching to it on trial", release.counter);
    let switched = switch(&system.system, "test");
    let healthy = switched.and_then(|()| {
        println!("release {}: switched, proving it healthy", release.counter);
        prove(cli, &trial)
    });
    match healthy {
        Ok(()) => {
            make_default(&system.system)?;
            // before saying it is kept: a timer left armed would take the box
            // off a release it says it keeps
            run("systemctl", &["stop", "commonty-revert.timer"])?;
            keep(cli, state, &trial);
            state.save(&cli.state)?;
            println!("release {} is kept", release.counter);
            Ok(Taken::Switched)
        }
        Err(why) => {
            println!("release {}: {why:#}; going back", release.counter);
            state.failed(&trial);
            state.save(&cli.state)?;
            switch(running, "test")?;
            run("systemctl", &["stop", "commonty-revert.timer"])?;
            bail!("release {} was rolled back", release.counter)
        }
    }
}

/// The boot check is what proves a release the box restarted into. The update
/// runs after it, so one that has failed by now will never say
fn boot_check_died() -> bool {
    run(
        "systemctl",
        &["is-failed", "--quiet", "commonty-boot-check.service"],
    )
    .is_ok()
}

/// Restart, using up one of the release's boot tries, so it is proved again or
/// the boot loader goes back
fn restart_unproved(counter: u64) -> Result<()> {
    println!("release {counter}: its boot check failed; restarting");
    run("systemctl", &["reboot"])
}

/// Kept: a release switched to still has to boot before it counts as healthy,
/// unless this box is told not to prove that
fn keep(cli: &Cli, state: &mut State, trial: &Trial) {
    state.kept(trial);
    if cli.no_boot_proof {
        state.booted();
    }
}

/// Whether this box's wave of the release's rollout has started, and the
/// rollout is not paused. If that cannot be read, it waits. Told to wait until
/// a time, it does not ask again before then, unless the admin asked for the
/// update now
fn may_start(cli: &Cli, release: &Release) -> bool {
    // Even the first wave asks: a failure anywhere can have paused the
    // entire rollout. Old manifests without a first wave keep their behavior.
    let Some(asker) = cli.rollout.as_deref().filter(|_| !release.order.is_empty()) else {
        return true;
    };
    let waiting = cli.state.join("rollout-wait.json");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if !cli.now {
        if let Some(wait) = rollout::Wait::load(&waiting, release.counter, now) {
            println!(
                "release {} waits: {} (asking again in {} minutes)",
                release.counter,
                wait.why,
                (wait.after - now).div_ceil(60)
            );
            return false;
        }
    }
    let (file, signature) = newest_files(cli);
    match rollout::ask(asker, &file, &signature) {
        Ok(answer) => {
            if let Err(why) = rollout::Wait::save(&waiting, release.counter, &answer, now) {
                println!("cannot keep the rollout's answer ({why:#})");
            }
            if answer.go {
                if !answer.why.is_empty() {
                    println!("release {}: {}", release.counter, answer.why);
                }
            } else {
                println!("release {} waits: {}", release.counter, answer.why);
            }
            answer.go
        }
        Err(why) => {
            println!(
                "release {} waits: cannot tell how its rollout is ({why:#})",
                release.counter
            );
            false
        }
    }
}

/// A release switched to is not healthy until the box has booted it: restart
/// into it in the window, once the disks are sure to open again
fn boot_tonight(
    cli: &Cli,
    state: &mut State,
    running: &str,
    coming: &Cell<bool>,
) -> Result<()> {
    let Some(u) = &state.unbooted else {
        return Ok(());
    };
    let counter = u.trial.counter;
    if running != u.trial.system {
        // someone moved the box on by hand: nothing here to prove
        return Ok(());
    }
    if fs::canonicalize("/run/booted-system")?.to_string_lossy() == u.trial.system {
        if boot_check_died() {
            return restart_unproved(counter);
        }
        state.booted();
        return state.save(&cli.state);
    }
    if !may_restart(cli, cli.now, counter, coming, || true)? {
        println!("release {counter} is to be booted in the restart window");
        return Ok(());
    }
    if let Some(command) = &cli.before_restart {
        run("sh", &["-c", command]).context("the disks might not open again: not restarting")?;
    }
    println!("release {counter}: restarting to prove it boots");
    run("systemctl", &["reboot"])
}

fn boot_check(cli: &Cli) -> Result<()> {
    let mut state = State::load(&cli.state)?;
    let Some(trial) = state.trial.clone() else {
        return booted_check(cli, &mut state);
    };
    if current()? != trial.system {
        // the boot loader went back, or someone chose another entry
        state.gave_up(&trial);
        state.save(&cli.state)?;
        println!(
            "release {} did not stay: this is another system",
            trial.counter
        );
        return go_back(&trial);
    }
    if !trial.restart {
        return Ok(());
    }
    state.reached(trial.counter);
    state.save(&cli.state)?;
    match prove(cli, &trial) {
        Ok(()) => {
            state.kept(&trial);
            state.save(&cli.state)?;
            println!("release {} is kept", trial.counter);
            Ok(())
        }
        Err(why) => {
            println!("release {}: {why:#}; restarting", trial.counter);
            run("systemctl", &["reboot"])?;
            bail!("release {} did not prove itself", trial.counter)
        }
    }
}

/// At boot, with no trial: a release switched to and not booted yet has now
/// booted and must prove itself, or booting it failed and the boot loader
/// went back
fn booted_check(cli: &Cli, state: &mut State) -> Result<()> {
    let Some(u) = state.unbooted.clone() else {
        return Ok(());
    };
    if current()? != u.trial.system {
        state.boot_failed();
        state.save(&cli.state)?;
        println!(
            "release {} did not boot: the release before it is kept",
            u.trial.counter
        );
        return go_back(&u.trial);
    }
    match prove(cli, &u.trial) {
        Ok(()) => {
            state.booted();
            state.save(&cli.state)?;
            println!("release {} has booted and is healthy", u.trial.counter);
            Ok(())
        }
        Err(why) => {
            println!("release {}: {why:#}; restarting", u.trial.counter);
            run("systemctl", &["reboot"])?;
            bail!("release {} did not prove itself", u.trial.counter)
        }
    }
}

/// Wait for the box to be healthy, up to the deadline
fn prove(cli: &Cli, trial: &Trial) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(cli.deadline);
    loop {
        // the release's own files, never the index: it is what the box needs
        // to reach, and an index may be rate-limited or behind
        let reached = || match &trial.base {
            Some(base) => {
                let place = release::Place {
                    base: base.clone(),
                    counter: Some(trial.counter),
                };
                release::fetch_at(&place, release::download, &cli.state, &cli.signers).is_ok()
            }
            None => newest(cli, None).map(|r| r.is_some()).unwrap_or(false),
        };
        let connected = cli
            .tunnel
            .as_deref()
            .map(|ready| move || health::tunnel_ready(ready));
        let connected = connected.as_ref().map(|f| f as &dyn Fn() -> bool);
        match health::check(&trial.before, trial.created, reached, connected) {
            Ok(()) => {
                let failed = health::newly_failed(&trial.before)?;
                if !failed.is_empty() {
                    println!("note: failed under this release: {}", failed.join(" "));
                }
                return Ok(());
            }
            Err(why) if Instant::now() >= until => return Err(why),
            Err(_) => std::thread::sleep(Duration::from_secs(5)),
        }
    }
}

/// The newest release's file and signature, as `newest` kept them
fn newest_files(cli: &Cli) -> (PathBuf, PathBuf) {
    (
        cli.state.join("newest.json"),
        cli.state.join("newest.json.sig"),
    )
}

/// The newest release any source has that a release key signed, and where
/// its files are. Its file and signature are kept as they came
fn newest(cli: &Cli, kept: Option<u64>) -> Result<Option<(Release, release::Place)>> {
    let mut best: Option<(Release, release::Place)> = None;
    let rules = cli.admission.as_deref().map(admission::load).transpose()?;
    for source in &cli.sources {
        // a signature that does not check out right after a release is most
        // often a cache still serving the old one beside the new file: asked
        // again shortly, not left to the next run
        let waits: Vec<std::time::Duration> = if cli.signature_retries.is_empty() {
            release::SIGNATURE_RETRIES.to_vec()
        } else {
            cli.signature_retries.iter().map(|s| std::time::Duration::from_secs(*s)).collect()
        };
        let got = release::retrying(&waits, std::thread::sleep, || {
            let place = release::locate(source, kept, release::download, &cli.state, &cli.signers)?;
            let signed = release::fetch_at(&place, release::download, &cli.state, &cli.signers)?;
            if let Some(rules) = &rules {
                admission::admit(
                    rules,
                    source,
                    &place,
                    &fs::read(cli.state.join("fetched.json"))?,
                    &cli.state.join("fetched.json.sig"),
                    &cli.signers,
                    &signed,
                    &cli.state,
                    release::download,
                )?;
            }
            Ok((signed, place))
        });
        match got {
            Ok(r) if best.as_ref().is_none_or(|b| r.0.counter > b.0.counter) => {
                let (file, signature) = newest_files(cli);
                fs::copy(cli.state.join("fetched.json"), &file)?;
                fs::copy(cli.state.join("fetched.json.sig"), signature)?;
                // its build provenance, for the control agent to show the controller
                let bundle = cli.state.join(admission::PROVENANCE);
                let kept = file.with_extension("json.sigstore.json");
                if bundle.exists() {
                    fs::copy(&bundle, &kept)?;
                } else {
                    let _ = fs::remove_file(&kept);
                }
                best = Some(r)
            }
            Ok(_) => {}
            Err(why) => println!("{source}: {why:#}"),
        }
    }
    Ok(best)
}

/// Bring the system here, and check it is bit for bit what was signed
fn fetch(cli: &Cli, system: &System, place: &release::Place) -> Result<()> {
    let free = update::free_bytes(Path::new("/nix/store"))?;
    // as much again as all of it: room for it beside what runs now
    if free < system.bytes {
        bail!(
            "no room: {} MB free, the release is {} MB",
            free / 1_000_000,
            system.bytes / 1_000_000
        );
    }
    // kept from being collected while it is on trial. Each path comes from
    // whichever cache has it: none is trusted, the digest below decides
    let root = cli.state.join("trial-root");
    let caches = caches(&cli.caches, place).join(" ");
    let mut args = vec![
        "--realise",
        &system.system,
        "--add-root",
        root.to_str().context("a path")?,
    ];
    for (name, value) in [
        ("substituters", caches.as_str()),
        ("require-sigs", "false"),
        ("max-jobs", "0"),
        // the same address serves each new release's files
        ("narinfo-cache-negative-ttl", "0"),
        ("narinfo-cache-positive-ttl", "0"),
    ] {
        args.extend(["--option", name, value]);
    }
    run("nix-store", &args).context("the caches do not have the whole of it")?;
    let here = release::closure(&system.system)?;
    if here.closure != system.closure
        || system
            .update_state_protocol
            .is_some_and(|p| here.update_state_protocol != Some(p))
        || system
            .release_signers
            .as_ref()
            .is_some_and(|s| here.release_signers.as_ref() != Some(s))
    {
        bail!("what arrived is not what was signed: refusing it");
    }
    Ok(())
}

/// An indexed source among the caches stands for the files of the release
/// found there
fn caches(caches: &[String], place: &release::Place) -> Vec<String> {
    caches
        .iter()
        .map(|c| {
            if !release::indexed(c) {
                c.clone()
            } else if place.base.starts_with(&format!("{c}/")) {
                place.base.clone()
            } else {
                release::latest(c)
            }
        })
        .collect()
}

fn switch(system: &str, action: &str) -> Result<()> {
    let program = format!("{system}/bin/switch-to-configuration");
    let status = Command::new(&program)
        .arg(action)
        .status()
        .with_context(|| format!("running {program}"))?;
    // 4: it switched, and some unit did not start. Whether that matters is
    // for the health check
    match status.code() {
        Some(0 | 4) => Ok(()),
        _ => bail!("{program} {action} failed ({status})"),
    }
}

/// Make the old system what the box boots again, where the release had taken
/// that place
fn go_back(trial: &Trial) -> Result<()> {
    let default = fs::canonicalize(PROFILE)?;
    if default.to_string_lossy() == trial.previous {
        return Ok(());
    }
    // as a new, newest entry: whichever came between has no say any more
    make_default(&trial.previous)
}

/// What the box boots from now on
fn make_default(system: &str) -> Result<()> {
    run("nix-env", &["--profile", PROFILE, "--set", system])?;
    switch(system, "boot")
}

fn current() -> Result<String> {
    Ok(fs::canonicalize("/run/current-system")?
        .to_string_lossy()
        .into_owned())
}

/// Whether to restart now. Else the time it will is said (`coming`), once
/// `may` allows it: nobody is told of a restart that is held back
fn may_restart(
    cli: &Cli,
    asked: bool,
    counter: u64,
    coming: &Cell<bool>,
    may: impl Fn() -> bool,
) -> Result<bool> {
    if cli.at_once {
        return Ok(may());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let board = Board::new(&cli.board);
    let open = |t| restart::open_at(cli.window.as_deref(), t);
    let said = match restart::due(now, cli.notice, asked, board.read()?, open)? {
        Due::Now => {
            let go = may();
            coming.set(go);
            return Ok(go);
        }
        Due::Wait(s) => s,
        Due::Say(s) => {
            if !may() {
                return Ok(false);
            }
            board.say(s)?;
            s
        }
    };
    coming.set(true);
    if !said.asked {
        println!("release {counter} waits for the restart window");
    }
    println!(
        "release {counter} restarts this box at {}",
        restart::clock(said.at, "%H:%M on %-d %B (%Z)")?
    );
    Ok(false)
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("running {program}"))?;
    if !status.success() {
        bail!("{program} {} failed ({status})", args.join(" "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_among_the_caches_is_the_release_found_there() {
        let gh = "https://github.com/o/r/releases".to_string();
        let flat = "http://192.168.1.250".to_string();
        let public = "https://cache.nixos.org".to_string();
        let all = [gh.clone(), flat.clone(), public.clone()];
        let indexed = release::Place {
            base: format!("{gh}/download/v0.7"),
            counter: Some(7),
        };
        assert_eq!(
            caches(&all, &indexed),
            [indexed.base.clone(), flat.clone(), public.clone()]
        );
        let fallen_back = release::Place {
            base: release::latest(&gh),
            counter: None,
        };
        assert_eq!(caches(&all, &fallen_back)[0], release::latest(&gh));
        let elsewhere = release::Place {
            base: flat.clone(),
            counter: None,
        };
        assert_eq!(
            caches(&all, &elsewhere),
            [release::latest(&gh), flat, public]
        );
    }
}

//! What a box remembers about releases, and the decisions that need nothing
//! but that memory
use crate::health::Before;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

/// A release that ran out of boot tries without ever reaching a running
/// system may only have been waiting for the network to open its disks: it is
/// offered this many times before it counts as failed
const UNREACHED_LIMIT: u32 = 2;

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct State {
    /// the release this box keeps: none until it has kept one
    pub counter: Option<u64>,
    /// Highest applicable signed authorization observed. Unlike `counter`,
    /// this never goes back when a trial fails or old software is restored.
    pub authorized: Option<u64>,
    pub trial: Option<Trial>,
    /// releases never to be tried again
    pub failed: Vec<u64>,
    /// Releases explicitly withdrawn by a signed rollback. Kept separate
    /// from local boot failures so reporting does not blame this machine.
    pub withdrawn: Vec<u64>,
    /// Last signed rollback accepted here, for per-box outcome reporting.
    pub rollback: Option<RollbackIntent>,
    /// releases that went away before their system ever ran, and how often
    unreached: BTreeMap<u64, u32>,
    /// the trial release whose system has run
    ran: Option<u64>,
    /// a release switched to and kept that this box has not booted yet: it
    /// is not healthy until it has (docs/design/os.md, Update order and
    /// reboots), and if booting it fails the release before it comes back
    pub unbooted: Option<Unbooted>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RollbackIntent {
    pub counter: u64,
    pub target: u64,
    pub withdrawn: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Unbooted {
    pub trial: Trial,
    /// what the box kept before it
    pub previous_counter: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Trial {
    pub counter: u64,
    pub system: String,
    pub previous: String,
    /// whether it is tried by restarting into it
    pub restart: bool,
    pub created: u64,
    pub before: Before,
    /// where the release's files are: reaching them is part of its health.
    /// None in a trial an older agent began
    #[serde(default)]
    pub base: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Plan {
    Try,
    /// not newer than what the box keeps
    Old,
    Failed,
}

impl State {
    pub fn load(dir: &Path) -> Result<Self> {
        match fs::read(dir.join("state.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("state.json"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Whole or not at all, and on the disk before anything depends on it
    pub fn save(&self, dir: &Path) -> Result<()> {
        let new = dir.join("state.json.new");
        fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        fs::File::open(&new)?.sync_all()?;
        fs::rename(&new, dir.join("state.json"))?;
        fs::File::open(dir)?.sync_all()?;
        Ok(())
    }

    pub fn plan(&self, counter: u64) -> Plan {
        match commonty_updates_core::plan(
            self.counter,
            self.authorized,
            counter,
            self.failed.contains(&counter),
            self.withdrawn.contains(&counter),
        ) {
            commonty_updates_core::Decision::Old => Plan::Old,
            commonty_updates_core::Decision::Failed => Plan::Failed,
            commonty_updates_core::Decision::Try => Plan::Try,
        }
    }

    pub fn authorize(&mut self, counter: u64) {
        self.authorized = Some(commonty_updates_core::authorize(self.authorized, counter));
    }

    pub fn newest_counter(&self) -> Option<u64> {
        self.authorized.max(self.counter)
    }

    /// Called only after signature/shape validation and plan == Try. Persist
    /// before touching software so an interrupted rollback still blocks the
    /// withdrawn manifest. The replacement's new counter remains monotonic.
    pub fn withdraw(&mut self, counter: u64, rollback: &crate::release::Rollback) {
        self.rollback = Some(RollbackIntent {
            counter,
            target: rollback.target,
            withdrawn: rollback.withdrawn,
        });
        if !self.withdrawn.contains(&rollback.withdrawn) {
            self.withdrawn.push(rollback.withdrawn);
        }
    }

    /// Kept: by a restart into it, which proves it boots, or switched to,
    /// which does not yet
    pub fn kept(&mut self, trial: &Trial) {
        self.authorize(trial.counter);
        let previous_counter = self.counter;
        self.counter = Some(trial.counter);
        self.trial = None;
        self.unreached.clear();
        self.unbooted = (!trial.restart).then(|| Unbooted {
            trial: trial.clone(),
            previous_counter,
        });
    }

    /// The kept release has booted and proved itself
    pub fn booted(&mut self) {
        self.unbooted = None;
    }

    /// Booting the release switched to failed and the boot loader went back:
    /// it has failed, and the box keeps what it kept before
    pub fn boot_failed(&mut self) -> Option<Unbooted> {
        let u = self.unbooted.take()?;
        self.failed.push(u.trial.counter);
        self.counter = u.previous_counter;
        Some(u)
    }

    pub fn failed(&mut self, trial: &Trial) {
        self.failed.push(trial.counter);
        self.trial = None;
    }

    pub fn reached(&mut self, counter: u64) {
        self.ran = Some(counter);
    }

    /// The box is no longer on the trial's system, and did not keep it
    pub fn gave_up(&mut self, trial: &Trial) {
        if !trial.restart || self.ran == Some(trial.counter) {
            return self.failed(trial);
        }
        let times = self.unreached.entry(trial.counter).or_default();
        *times += 1;
        if *times >= UNREACHED_LIMIT {
            return self.failed(trial);
        }
        self.trial = None;
    }
}

/// Whether moving to `new` needs a restart: its kernel, early boot or kernel
/// command line differ from what this boot used
// (the box report says the same of /sys/class/power_supply,
// os/base/alerts/report.sh)
/// Whether a box with a battery runs on it: no mains or USB-C supply online. A
/// mouse's or a phone's battery (scope Device) is not the box's; where the
/// kernel lists no supply, the battery says which way it goes
pub fn on_battery(supplies: &Path) -> bool {
    let (mut battery, mut discharging, mut listed, mut online) = (false, false, false, false);
    // the kernel's answers under /sys, not files kept: what is not there says
    // nothing, and a kernel without the class has no battery
    let entries = match std::fs::read_dir(supplies) {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    for at in entries.flatten() {
        let say = |name: &str| match std::fs::read_to_string(at.path().join(name)) {
            Ok(said) => said.trim().to_string(),
            Err(_) => String::new(),
        };
        if say("scope") == "Device" {
            continue;
        }
        let kind = say("type");
        if kind == "Battery" {
            if say("present") != "0" {
                battery = true;
                discharging |= say("status") == "Discharging";
            }
        } else if kind == "Mains" || kind.starts_with("USB") {
            listed = true;
            online |= say("online") != "0";
        }
    }
    battery && !online && (listed || discharging)
}

pub fn needs_restart(booted: &Path, new: &Path) -> Result<bool> {
    for part in ["kernel", "initrd", "kernel-modules"] {
        if fs::canonicalize(booted.join(part))? != fs::canonicalize(new.join(part))? {
            return Ok(true);
        }
    }
    Ok(fs::read(booted.join("kernel-params"))? != fs::read(new.join("kernel-params"))?)
}

pub fn free_bytes(path: &Path) -> Result<u64> {
    let out = Command::new("df")
        .args(["--output=avail", "--block-size=1"])
        .arg(path)
        .output()
        .context("running df")?;
    String::from_utf8(out.stdout)?
        .lines()
        .nth(1)
        .context("df said nothing")?
        .trim()
        .parse()
        .context("df's number")
}

/// Is `hour` in a window written 3-5 (3:00 up to 5:00; 23-2 wraps)
pub fn within(window: &str, hour: u64) -> Result<bool> {
    let (from, to) = window.split_once('-').context("a window is written 3-5")?;
    let (from, to): (u64, u64) = (from.parse()?, to.parse()?);
    if from > 23 || to > 24 || from == to {
        bail!("{window} is not a window of hours");
    }
    Ok(if from < to {
        (from..to).contains(&hour)
    } else {
        hour >= from || hour < to
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::Network;

    fn trial(counter: u64, restart: bool) -> Trial {
        Trial {
            counter,
            system: "new".into(),
            previous: "old".into(),
            restart,
            created: 0,
            before: Before {
                failed: vec![],
                network: Network::Reached,
                tunnel: None,
            },
            base: None,
        }
    }

    #[test]
    fn a_trial_an_older_agent_began_still_loads() {
        let old = r#"{"counter":3,"system":"s","previous":"p","restart":true,"created":1,
            "before":{"failed":[],"network":"Reached"}}"#;
        assert_eq!(serde_json::from_str::<Trial>(old).unwrap().base, None);
    }

    #[test]
    fn never_older_and_never_a_failed_one_again() {
        let mut s = State::default();
        assert_eq!(s.plan(0), Plan::Try);
        s.kept(&trial(0, false));
        assert_eq!(s.plan(0), Plan::Old);
        s.kept(&trial(3, false));
        assert_eq!(s.plan(3), Plan::Old);
        assert_eq!(s.plan(2), Plan::Old);
        s.failed(&trial(4, false));
        assert_eq!(s.plan(4), Plan::Failed);
        assert_eq!(s.plan(5), Plan::Try);
    }

    #[test]
    fn withdrawn_release_stays_blocked_after_restart_or_failed_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = State::default();
        state.kept(&trial(4, true));
        let rollback = crate::release::Rollback {
            withdrawn: 8,
            target: 4,
        };
        state.withdraw(9, &rollback);
        state.withdraw(9, &rollback);
        state.save(dir.path()).unwrap();
        let mut state = State::load(dir.path()).unwrap();
        assert_eq!(state.withdrawn, [8]);
        assert_eq!(state.rollback.as_ref().unwrap().counter, 9);
        assert_eq!(state.plan(8), Plan::Failed);
        assert_eq!(state.plan(9), Plan::Try);
        // Restoring release 4's software is release 9, not a lower counter.
        state.kept(&trial(9, true));
        state.save(dir.path()).unwrap();
        let state = State::load(dir.path()).unwrap();
        assert_eq!(state.counter, Some(9));
        for old in [4, 8, 9] {
            assert_eq!(state.plan(old), Plan::Old);
        }
        assert_eq!(state.plan(10), Plan::Try);
        // If the rollback fails its trial, neither it nor the withdrawn
        // release becomes eligible again, even though software stayed old.
        let mut failed = State::default();
        failed.kept(&trial(4, true));
        failed.withdraw(9, &rollback);
        failed.authorize(9);
        failed.reached(9);
        failed.gave_up(&trial(9, true));
        failed.save(dir.path()).unwrap();
        let failed = State::load(dir.path()).unwrap();
        assert_eq!(failed.plan(8), Plan::Old);
        assert_eq!(failed.plan(7), Plan::Old);
        assert_eq!(failed.plan(9), Plan::Failed);
        assert_eq!(failed.plan(10), Plan::Try);
    }

    #[test]
    fn newer_authorization_supersedes_offline_orders_even_before_install() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = State::default();
        s.kept(&trial(3, true));
        s.authorize(10);
        s.authorize(8);
        s.save(dir.path()).unwrap();
        let s = State::load(dir.path()).unwrap();
        assert_eq!(s.newest_counter(), Some(10));
        assert_eq!(s.counter, Some(3));
        assert_eq!(s.plan(9), Plan::Old);
        // An interrupted download of the current authorization may retry.
        assert_eq!(s.plan(10), Plan::Try);
        assert_eq!(s.plan(11), Plan::Try);
    }

    #[test]
    fn a_release_that_never_ran_gets_a_second_chance_only() {
        let mut s = State::default();
        s.gave_up(&trial(1, true));
        assert_eq!(s.plan(1), Plan::Try);
        s.gave_up(&trial(1, true));
        assert_eq!(s.plan(1), Plan::Failed);
    }

    #[test]
    fn one_that_ran_and_went_away_has_failed() {
        let mut s = State::default();
        s.reached(1);
        s.gave_up(&trial(1, true));
        assert_eq!(s.plan(1), Plan::Failed);
        // and so has a switched one, which was running when it was lost
        s.gave_up(&trial(2, false));
        assert_eq!(s.plan(2), Plan::Failed);
    }

    #[test]
    fn a_switched_release_is_kept_but_not_booted_until_it_has_been() {
        let mut s = State::default();
        s.kept(&trial(1, true));
        assert!(s.unbooted.is_none());
        s.kept(&trial(2, false));
        assert_eq!(s.unbooted.as_ref().unwrap().trial.counter, 2);
        assert_eq!(s.plan(2), Plan::Old);
        s.booted();
        assert!(s.unbooted.is_none());
        // the next one fails to boot: the one before is kept again, and it
        // is never tried again
        s.kept(&trial(3, false));
        let gone = s.boot_failed().unwrap();
        assert_eq!(gone.trial.counter, 3);
        assert_eq!(s.counter, Some(2));
        assert_eq!(s.plan(3), Plan::Failed);
        assert!(s.boot_failed().is_none());
        // a restart into a newer one proves booting for good
        s.kept(&trial(4, false));
        s.kept(&trial(5, true));
        assert!(s.unbooted.is_none());
        // a state written before this loads, with nothing unbooted
        let old: State = serde_json::from_str(r#"{"counter":3,"failed":[]}"#).unwrap();
        assert!(old.unbooted.is_none());
    }

    #[test]
    fn windows() {
        assert!(within("3-5", 3).unwrap() && !within("3-5", 5).unwrap());
        assert!(within("23-2", 0).unwrap() && !within("23-2", 12).unwrap());
        assert!(within("5-5", 0).is_err() && within("x", 0).is_err());
    }
}

#[cfg(test)]
mod power_tests {
    use super::on_battery;

    // as tests/alerts/power.sh, which the report is tried with
    #[test]
    fn only_a_box_with_a_battery_and_no_supply_online_is_on_battery() {
        let on = |supplies: &[(&str, &[(&str, &str)])]| {
            let dir = std::env::temp_dir().join(format!("commonty-power-{}-{:?}", std::process::id(), std::thread::current().id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, files) in supplies {
                std::fs::create_dir_all(dir.join(name)).unwrap();
                for (file, value) in *files {
                    std::fs::write(dir.join(name).join(file), format!("{value}\n")).unwrap();
                }
            }
            let said = on_battery(&dir);
            std::fs::remove_dir_all(&dir).unwrap();
            said
        };
        let ac = |online| ("AC", vec![("type", "Mains"), ("online", online)]);
        let (out, in_) = (ac("0"), ac("1"));
        let bat: (&str, &[(&str, &str)]) = ("BAT0", &[("type", "Battery"), ("status", "Discharging")]);
        let mouse: (&str, &[(&str, &str)]) = ("mouse", &[("type", "Battery"), ("scope", "Device"), ("status", "Discharging")]);
        assert!(!on(&[]));
        assert!(!on(&[(out.0, &out.1)]));
        assert!(!on(&[(out.0, &out.1), mouse]));
        assert!(!on(&[(in_.0, &in_.1), bat]));
        assert!(on(&[(out.0, &out.1), bat]));
        assert!(!on(&[(out.0, &out.1), bat, ("usbc", &[("type", "USB"), ("online", "1")])]));
        assert!(on(&[bat]));
        assert!(!on(&[("BAT0", &[("type", "Battery"), ("status", "Full")])]));
    }
}

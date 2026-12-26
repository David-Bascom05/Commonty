//! A box takes the newest release now, outside its restart window
//! (docs/design/os.md, Update order and reboots, and Updates in waves). The box's own
//! commonty-update-now service does it, with every check the timer's update
//! makes; this starts it and follows it to the end, or to the time the box says
//! it restarts at
use super::tunnel;
use crate::install::Scratch;
use anyhow::{bail, Context, Result};
use commonty::release;
use commonty::update::State;
use commonty::FLEET;
use serde::Deserialize;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(clap::Args)]
pub struct Update {
    /// The box's name
    name: String,
    /// The admin's key
    #[arg(short = 'i', long)]
    identity: Option<PathBuf>,
    /// The box's address on the house's network. Through its tunnel, if unset
    #[arg(long)]
    address: Option<String>,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// Minutes to wait for the box to come back from its restarts
    #[arg(long, default_value_t = 45)]
    wait: u64,
    /// The release it must end on or past, as 0.44 or 44. The newest signed
    /// release for it that this machine can see, if unset
    #[arg(long)]
    expect: Option<String>,
    /// Restart at once if the release needs it. Else the box restarts half an
    /// hour later, so that those using it are told
    #[arg(long)]
    at_once: bool,
}

impl Update {
    fn unit(&self) -> &'static str {
        if self.at_once {
            "commonty-update-at-once"
        } else {
            "commonty-update-now"
        }
    }

    /// `script` for the unit asked for
    fn script(&self, script: &str) -> String {
        script.replace("UNIT", self.unit())
    }
}

/// Seconds to wait before asking a box that stayed behind again: right
/// after a release it can still be handed the index from before it
const AGAIN: [u64; 2] = [20, 60];

/// Start the update and print its log until it ends, or the box restarts
const START: &str = "
echo \"boot $(cat /proc/sys/kernel/random/boot_id)\"
if ! systemctl cat UNIT.service >/dev/null 2>&1; then
  echo missing
  exit 0
fi
since=$(( $(date +%s) + 1 ))
sleep 1
sudo journalctl -f -q -o cat -u UNIT.service --since=@$since &
log=$!
sudo systemctl start UNIT.service
until systemctl show -p ActiveState --value UNIT.service | grep -qxE 'inactive|failed'; do
  sleep 2
done
sleep 1
kill $log
echo \"result $(systemctl show -p Result --value UNIT.service)\"
";

/// How the box is: this boot, its boot check, what it keeps, and what the
/// boot check said this boot
const STATUS: &str = "
echo \"boot $(cat /proc/sys/kernel/random/boot_id)\"
echo \"check $(systemctl show -p ActiveState --value commonty-boot-check.service)\"
echo \"now $(systemctl show -p ActiveState --value UNIT.service)\"
echo \"state $(sudo cat /var/lib/commonty/update/state.json 2>/dev/null | tr -d '\\n')\"
sudo journalctl -b -q -o cat -u commonty-boot-check.service
";

pub fn run(args: &Update) -> Result<()> {
    let expected = expected(args)?;
    let remote = Remote::new(args);
    println!("{}: updating now, outside the restart window", args.name);
    let waits = AGAIN.map(Duration::from_secs);
    settle(&args.name, expected, &waits, std::thread::sleep, || {
        once(args, &remote)
    })
}

/// How one update ended
enum Ended {
    On(Box<State>),
    /// the box said when it restarts into the release
    Restarts(String),
}

/// Update until the box is on `expected` or past it, asking again after each
/// of `waits`; behind after the last, it is an error
fn settle(
    name: &str,
    expected: Option<u64>,
    waits: &[Duration],
    sleep: impl Fn(Duration),
    mut once: impl FnMut() -> Result<Ended>,
) -> Result<()> {
    let mut waits = waits.iter();
    loop {
        let state = match once()? {
            Ended::On(state) => *state,
            Ended::Restarts(when) => {
                println!(
                    "{name}: {when}, and goes on by itself. Those using it are told; \
                     `commonty update {name} --at-once` does not wait"
                );
                return Ok(());
            }
        };
        let Some(want) = expected else {
            println!("{name}: on {}", kept(&state));
            return Ok(());
        };
        if state.counter.is_some_and(|c| c >= want) {
            println!("{name}: on {}", kept(&state));
            return Ok(());
        }
        if state.failed.contains(&want) {
            bail!(
                "{name}: release {want} failed on it before and is not tried again; it keeps {}",
                kept(&state)
            );
        }
        match waits.next() {
            Some(wait) => {
                println!(
                    "{name}: still on {}, but release {want} is out: it may have been \
                     handed the index from before it; asking again in {}s",
                    kept(&state),
                    wait.as_secs()
                );
                sleep(*wait);
            }
            None => bail!(
                "{name}: stayed on {} where release {want} is the newest: it did not take it.\n\
                 Its log: `commonty ssh {name} -- journalctl -u commonty-update-now`",
                kept(&state)
            ),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    #[serde(default)]
    release_sources: Vec<String>,
    #[serde(default)]
    release_keys: Vec<String>,
}

/// The release the box should end on: the one the admin names, or the
/// newest this machine can see, signed, that has something for it
fn expected(args: &Update) -> Result<Option<u64>> {
    let name = &args.name;
    if let Some(expect) = &args.expect {
        let counter = expect
            .strip_prefix("0.")
            .unwrap_or(expect)
            .parse()
            .with_context(|| format!("--expect {expect:?} is not a release, as 0.44"))?;
        return Ok(Some(counter));
    }
    let text = fs::read_to_string(args.repo.join(FLEET).join("fleet.json"))
        .context("reading fleet.json")?;
    let fleet: Fleet = serde_json::from_str(&text).context("fleet.json")?;
    let work = Scratch::new()?;
    let seen = newest_for(
        name,
        &fleet.release_sources,
        &fleet.release_keys,
        release::download,
        &work.0,
    );
    match &seen {
        Ok(Some(n)) => println!("{name}: release {n} is the newest for it"),
        Ok(None) => println!("{name}: no published release has anything for it"),
        Err(why) => println!(
            "{name}: cannot tell which release is the newest ({why:#}): \
             --expect says which it must end on"
        ),
    }
    Ok(seen.ok().flatten())
}

/// The newest release any source has, signed by a release key, that names
/// `name`: what a box reads, read the same way
fn newest_for(
    name: &str,
    sources: &[String],
    keys: &[String],
    get: impl Fn(&str, &Path, u64) -> Result<()> + Copy,
    work: &Path,
) -> Result<Option<u64>> {
    let signers = work.join("signers");
    fs::write(&signers, release::allowed_signers(keys))?;
    let mut newest = None;
    let mut errors = Vec::new();
    for source in sources {
        let got = release::locate(source, None, get, work, &signers)
            .and_then(|place| release::fetch_at(&place, get, work, &signers));
        match got {
            Ok(r) if r.boxes.contains_key(name) => newest = newest.max(Some(r.counter)),
            Ok(_) => {}
            Err(why) => errors.push(format!("{source}: {why:#}")),
        }
    }
    if newest.is_none() && !errors.is_empty() {
        bail!("{}", errors.join("; "));
    }
    Ok(newest)
}

/// One update on the box, followed to its end: what it keeps then
fn once(args: &Update, remote: &Remote) -> Result<Ended> {
    let started = remote.start()?;
    // a connection that ended before the update did: the box is restarting,
    // and its last words may not have come through
    let restarting = match started.result {
        Some(_) => started.restarting.map(Some),
        // the connection ended before the update did: the box is restarting,
        // and its last words may not have come through
        None => Some(started.restarting.or(started.last)),
    };
    let Some(counter) = restarting else {
        let status = remote.status()?;
        finish(args, &started, &status)?;
        return Ok(match started.restarts {
            Some(when) => Ended::Restarts(when),
            None => Ended::On(Box::new(status.state)),
        });
    };
    match counter {
        Some(counter) => println!("{}: restarting into release {counter}", args.name),
        None => println!("{}: the connection ended: it is restarting", args.name),
    }
    let status = remote.back(&started.boot, counter, started.restarting.is_some())?;
    let state = &status.state;
    if let Some(counter) = counter {
        if state.counter == Some(counter) {
            println!("{}: back up on release {counter}", args.name);
            return Ok(Ended::On(Box::new(status.state)));
        }
        if state.failed.contains(&counter) {
            bail!(
                "{}: release {counter} failed and was rolled back; it keeps {}",
                args.name,
                kept(state)
            );
        }
    }
    println!("{}: back up; it keeps {}", args.name, kept(state));
    Ok(Ended::On(Box::new(status.state)))
}

/// No restart: the update ended on the box
fn finish(args: &Update, started: &Started, status: &Status) -> Result<()> {
    let name = &args.name;
    if let Some(why) = &started.waits {
        bail!(
            "{name}: {why}\n\
             The rollout puts {name} in a later wave, or is paused, and no box \
             skips its wave. A fix that cannot wait is released for every box at once: \
             `commonty release --urgent`"
        );
    }
    if started.result.as_deref() != Some("success") {
        bail!(
            "{name}: the update failed ({}); it keeps {}",
            started.result.as_deref().unwrap_or("no result"),
            kept(&status.state)
        );
    }
    Ok(())
}

fn kept(state: &State) -> String {
    match state.counter {
        Some(n) => format!("release {n}"),
        None => "the system it was installed with".into(),
    }
}

/// What starting the update showed
#[derive(Default)]
struct Started {
    boot: String,
    /// the release it is restarting into, if it is
    restarting: Option<u64>,
    /// the last release a line named
    last: Option<u64>,
    /// why it does not start the release yet
    waits: Option<String>,
    /// when it restarts, as the box said it
    restarts: Option<String>,
    result: Option<String>,
    /// the box's release has no such unit
    missing: bool,
}

impl Started {
    /// Take in one line of the box's log; whether to show it
    fn read(&mut self, line: &str) -> bool {
        if let Some(boot) = line.strip_prefix("boot ") {
            self.boot = boot.trim().to_string();
            return false;
        }
        if line == "missing" {
            self.missing = true;
            return false;
        }
        if let Some(result) = line.strip_prefix("result ") {
            self.result = Some(result.trim().to_string());
            return false;
        }
        let counter = release_of(line);
        self.last = counter.or(self.last);
        if line.contains(": restarting") {
            self.restarting = counter.or(self.restarting);
        }
        if line.contains(" restarts this box at ") {
            self.restarts = Some(line.to_string());
        }
        if line.contains(" waits") {
            self.waits = Some(line.to_string());
        }
        shown(line)
    }
}

/// The agent's own lines, not every path it downloads
fn shown(line: &str) -> bool {
    ["release ", "no ", "note: ", "Error: "]
        .iter()
        .any(|p| line.starts_with(p))
}

/// N in "release N...", where a line has it
fn release_of(line: &str) -> Option<u64> {
    let rest = line.strip_prefix("release ")?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

struct Status {
    boot: String,
    check: String,
    /// the update's own unit
    now: String,
    state: State,
    log: Vec<String>,
}

fn parse_status(text: &str) -> Result<Status> {
    let mut lines = text.lines();
    let mut field = |name: &str| -> Result<String> {
        let line = lines.next().context("the box's answer was cut short")?;
        line.strip_prefix(name)
            .and_then(|l| l.strip_prefix(' ').or(Some(l)))
            .map(str::to_string)
            .with_context(|| format!("the box's answer has no {name}"))
    };
    let boot = field("boot")?;
    let check = field("check")?;
    let now = field("now")?;
    let state = field("state")?;
    let state = if state.trim().is_empty() {
        State::default()
    } else {
        serde_json::from_str(&state).context("the box's update state")?
    };
    Ok(Status {
        boot,
        check,
        now,
        state,
        log: lines.map(str::to_string).collect(),
    })
}

/// The box, as this admin reaches it
struct Remote<'a> {
    args: &'a Update,
}

impl<'a> Remote<'a> {
    fn new(args: &'a Update) -> Self {
        Self { args }
    }

    fn ssh(&self) -> Result<(Command, Scratch)> {
        let (mut ssh, work) = tunnel::connect(
            &self.args.repo,
            &self.args.name,
            self.args.identity.as_deref(),
            self.args.address.as_deref(),
            // a restart is seen as soon as it happens
            &[
                "BatchMode=yes",
                "ConnectTimeout=15",
                "ServerAliveInterval=5",
                "ServerAliveCountMax=3",
            ],
        )?;
        ssh.args(["bash", "-s"]);
        Ok((ssh, work))
    }

    /// Start the update, showing its lines as they come
    fn start(&self) -> Result<Started> {
        let (mut ssh, work) = self.ssh()?;
        let mut child = ssh
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("running ssh")?;
        child
            .stdin
            .take()
            .context("no stdin")?
            .write_all(self.args.script(START).as_bytes())?;
        let mut started = Started::default();
        let out = child.stdout.take().context("no stdout")?;
        for line in BufReader::new(out).lines() {
            let line = line?;
            if started.read(&line) {
                println!("{}: {line}", self.args.name);
            }
        }
        let status = child.wait()?;
        drop(work);
        if started.boot.is_empty() {
            bail!("could not reach {} ({status})", self.args.name);
        }
        if started.missing && self.args.at_once {
            bail!(
                "{0} runs a release from before `--at-once`: `commonty update {0}` \
                 without it restarts at once there",
                self.args.name
            );
        }
        if started.missing {
            bail!(
                "{} runs a release from before `commonty update`: it updates in its window",
                self.args.name
            );
        }
        Ok(started)
    }

    fn status(&self) -> Result<Status> {
        let (mut ssh, work) = self.ssh()?;
        let mut child = ssh
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("running ssh")?;
        child
            .stdin
            .take()
            .context("no stdin")?
            .write_all(self.args.script(STATUS).as_bytes())?;
        let out = child.wait_with_output()?;
        drop(work);
        if !out.status.success() {
            bail!("{} does not answer", self.args.name);
        }
        parse_status(&String::from_utf8(out.stdout)?)
    }

    /// Wait until the box is up on another boot, with nothing on trial and
    /// its boot check done
    /// `sure`: the box said it is restarting, rather than going quiet
    fn back(&self, boot: &str, counter: Option<u64>, sure: bool) -> Result<Status> {
        let name = &self.args.name;
        let until = Instant::now() + Duration::from_secs(self.args.wait * 60);
        let mut away = false;
        let mut boots = vec![boot.to_string()];
        let mut said = 0;
        let mut idle = 0;
        loop {
            if Instant::now() >= until {
                let on = counter.map_or("a release".into(), |c| format!("release {c}"));
                bail!(
                    "{name} did not settle on {on} within {} minutes: \
                     look with `commonty ssh {name}`",
                    self.args.wait
                );
            }
            let status = match self.status() {
                Ok(s) => s,
                Err(_) => {
                    if !away {
                        println!("{name}: waiting for it to come back");
                        away = true;
                    }
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
            };
            if boots.last() != Some(&status.boot) {
                if boots.len() > 1 {
                    println!("{name}: restarted again");
                }
                boots.push(status.boot.clone());
                said = 0;
                away = false;
            }
            for line in status.log.iter().skip(said).filter(|l| shown(l)) {
                println!("{name}: {line}");
            }
            said = said.max(status.log.len());
            // still on the same boot, with the update over a while: it ended
            // without restarting after all
            idle = match (sure, boots.len(), status.now.as_str()) {
                (false, 1, "inactive" | "failed") => idle + 1,
                _ => 0,
            };
            if idle >= 6 {
                bail!(
                    "{name}: the update ended without restarting; its log: \
                     `commonty ssh {name} -- journalctl -u {}`",
                    self.args.unit()
                );
            }
            let settled = boots.len() > 1
                && matches!(status.check.as_str(), "active" | "failed")
                && status.state.trial.is_none()
                && status.state.unbooted.is_none();
            if settled {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_says_where_it_is() {
        let mut s = Started::default();
        assert!(!s.read("boot abc"));
        assert_eq!(s.boot, "abc");
        assert!(s.read("release 7: downloading"));
        assert!(!s.read("copying path '/nix/store/x' from 'http://cache'..."));
        assert!(s.read("release 7: restarting into it"));
        assert_eq!(s.restarting, Some(7));
        assert!(!s.read("result success"));
        assert_eq!(s.result.as_deref(), Some("success"));

        let mut w = Started::default();
        w.read("release 8 waits: the tenth starts once the first wave has had a day on it");
        assert_eq!(
            w.waits.as_deref(),
            Some("release 8 waits: the tenth starts once the first wave has had a day on it")
        );
        assert!(w.restarting.is_none());

        let mut r = Started::default();
        let line = "release 8 restarts this box at 23:40 on 26 December (UTC)";
        assert!(r.read(line));
        assert_eq!(r.restarts.as_deref(), Some(line));
        assert!(r.restarting.is_none() && r.waits.is_none());

        let mut b = Started::default();
        b.read("release 9 is to be booted in the restart window");
        b.read("release 9: restarting to prove it boots");
        assert_eq!(b.restarting, Some(9));
        assert_eq!(release_of("release 12 is kept"), Some(12));
        assert_eq!(release_of("no release can be had"), None);
    }

    #[test]
    fn a_status_is_read_whole() {
        let s = parse_status(
            "boot b1\ncheck active\nnow inactive\nstate {\"counter\": 3,  \"failed\": [4]}\nrelease 3 is kept\n",
        )
        .unwrap();
        assert_eq!((s.boot.as_str(), s.check.as_str()), ("b1", "active"));
        assert_eq!(s.state.counter, Some(3));
        assert_eq!(s.state.failed, [4]);
        assert_eq!(s.log, ["release 3 is kept"]);
        let empty = parse_status("boot b2\ncheck activating\nnow active\nstate \n").unwrap();
        assert_eq!(empty.now, "active");
        assert_eq!(empty.state.counter, None);
        assert!(parse_status("boot b3\n").is_err());
    }
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::process::Command;

    const SOURCE: &str = "https://github.com/o/r/releases";
    const BOX: &str = "home1";

    /// A release key in `dir`, its public half, and GitHub's files for
    /// releases 43 and 44 of BOX
    struct Published {
        dir: tempfile::TempDir,
        public: String,
        files: HashMap<String, Vec<u8>>,
    }

    impl Published {
        fn new() -> Published {
            let dir = tempfile::tempdir().unwrap();
            let made = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(dir.path().join("key"))
                .status()
                .unwrap();
            assert!(made.success());
            let public = fs::read_to_string(dir.path().join("key.pub")).unwrap();
            let mut p = Published {
                dir,
                public: public.trim().into(),
                files: HashMap::new(),
            };
            for n in [43, 44] {
                let words = serde_json::to_vec(&serde_json::json!({
                    "counter": n, "rev": "r", "created": 1,
                    "boxes": {BOX: {"system": format!("/nix/store/s{n}"), "closure": "c", "bytes": 1}},
                }))
                .unwrap();
                let base = release::base(SOURCE, &release::tag(n));
                let sig = p.sign(release::NAMESPACE, &words);
                p.files.insert(format!("{base}/release.json"), words);
                p.files.insert(format!("{base}/release.json.sig"), sig);
            }
            p
        }

        fn sign(&self, namespace: &str, words: &[u8]) -> Vec<u8> {
            let file = self.dir.path().join("to-sign");
            fs::write(&file, words).unwrap();
            let _ = fs::remove_file(self.dir.path().join("to-sign.sig"));
            let signed = Command::new("ssh-keygen")
                .args(["-q", "-Y", "sign", "-n", namespace, "-f"])
                .arg(self.dir.path().join("key"))
                .arg(&file)
                .status()
                .unwrap();
            assert!(signed.success());
            fs::read(self.dir.path().join("to-sign.sig")).unwrap()
        }

        /// The signed index naming release `n`
        fn index(&self, n: u64) -> Vec<u8> {
            let words = serde_json::to_vec(&release::Newest::os(SOURCE, n)).unwrap();
            release::envelope(&words, &self.sign(release::INDEX_NAMESPACE, &words))
        }

        /// GitHub, with each read of the index answered by the next of
        /// `indexes`, the last for good
        fn github<'a>(
            &'a self,
            indexes: &'a RefCell<Vec<Vec<u8>>>,
        ) -> impl Fn(&str, &Path, u64) -> Result<()> + Copy + 'a {
            move |url: &str, to: &Path, _most: u64| {
                let path = url.split('?').next().unwrap();
                let body = if path == release::signed_index_url(SOURCE) {
                    let mut left = indexes.borrow_mut();
                    if left.len() > 1 {
                        left.remove(0)
                    } else {
                        left[0].clone()
                    }
                } else {
                    self.files.get(path).cloned().with_context(|| format!("404 {url}"))?
                };
                fs::write(to, body)?;
                Ok(())
            }
        }

        /// A box keeping release 43 that runs its update against `get`: what
        /// it keeps after each run
        fn on_box(
            &self,
            get: impl Fn(&str, &Path, u64) -> Result<()> + Copy,
            kept: &Cell<u64>,
            runs: &Cell<u32>,
        ) -> Result<State> {
            runs.set(runs.get() + 1);
            let work = self.dir.path().join("box");
            fs::create_dir_all(&work)?;
            let signers = work.join("signers");
            fs::write(&signers, release::allowed_signers(std::slice::from_ref(&self.public)))?;
            let place = release::locate(SOURCE, Some(kept.get()), get, &work, &signers)?;
            let r = release::fetch_at(&place, get, &work, &signers)?;
            if r.counter > kept.get() && r.boxes.contains_key(BOX) {
                kept.set(r.counter);
            }
            let mut state = State::default();
            state.counter = Some(kept.get());
            Ok(state)
        }
    }

    const WAITS: [Duration; 2] = [Duration::from_secs(20), Duration::from_secs(60)];

    // Release 44 is out and the admin's machine sees it; the box is first
    // handed the index from before it, and stays on 43. It is asked again
    // after a wait, reads 44, and the update ends on it
    #[test]
    fn a_stale_index_then_the_fresh_one_ends_on_the_new_release() {
        let p = Published::new();
        let fresh = RefCell::new(vec![p.index(44)]);
        let admin = p.dir.path().join("admin");
        fs::create_dir_all(&admin).unwrap();
        let expected =
            newest_for(BOX, &[SOURCE.into()], std::slice::from_ref(&p.public), p.github(&fresh), &admin).unwrap();
        assert_eq!(expected, Some(44));
        // nothing for another box
        assert_eq!(
            newest_for("other", &[SOURCE.into()], std::slice::from_ref(&p.public), p.github(&fresh), &admin)
                .unwrap(),
            None
        );

        let stale_first = RefCell::new(vec![p.index(43), p.index(44)]);
        let (kept, runs) = (Cell::new(43), Cell::new(0));
        let slept = RefCell::new(Vec::new());
        settle(BOX, expected, &WAITS, |d| slept.borrow_mut().push(d), || {
            p.on_box(p.github(&stale_first), &kept, &runs).map(|s| Ended::On(Box::new(s)))
        })
        .unwrap();
        assert_eq!(kept.get(), 44);
        assert_eq!(runs.get(), 2);
        assert_eq!(*slept.borrow(), [WAITS[0]]);
    }

    // A box that never sees release 44 is not reported as updated: asked
    // again after each wait, then an error naming both releases
    #[test]
    fn a_box_that_stays_behind_is_an_error() {
        let p = Published::new();
        let stale = RefCell::new(vec![p.index(43)]);
        let (kept, runs) = (Cell::new(43), Cell::new(0));
        let slept = RefCell::new(Vec::new());
        let err = settle(BOX, Some(44), &WAITS, |d| slept.borrow_mut().push(d), || {
            p.on_box(p.github(&stale), &kept, &runs).map(|s| Ended::On(Box::new(s)))
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("stayed on release 43 where release 44 is the newest"), "{err}");
        assert_eq!(kept.get(), 43);
        assert_eq!(runs.get(), 3, "once, then once after each wait");
        assert_eq!(*slept.borrow(), WAITS);

        // a release that failed there is not waited for
        let failed = settle(BOX, Some(44), &WAITS, |_| panic!("waited"), || {
            let mut s = State::default();
            s.counter = Some(43);
            s.failed = vec![44];
            Ok(Ended::On(Box::new(s)))
        })
        .unwrap_err()
        .to_string();
        assert!(failed.contains("release 44 failed on it before"), "{failed}");

        // on it, or past it, or nothing expected: done at once
        for (expected, on) in [(Some(44), 44), (Some(44), 45), (None, 43)] {
            settle(BOX, expected, &WAITS, |_| panic!("waited"), || {
                let mut s = State::default();
                s.counter = Some(on);
                Ok(Ended::On(Box::new(s)))
            })
            .unwrap();
        }
        // the box said when it restarts: nothing more to wait for here
        settle(BOX, Some(44), &WAITS, |_| panic!("waited"), || {
            Ok(Ended::Restarts("release 44 restarts this box at 23:40".into()))
        })
        .unwrap();
        // what the box saw is shown
        let mut s = Started::default();
        assert!(s.read("no newer release: the newest it found is release 43"));
        assert_eq!(s.last, None);
    }
}

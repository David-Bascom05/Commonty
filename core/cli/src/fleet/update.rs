//! A box takes the newest release now, outside its restart window
//! (docs/design/os.md, Update order and reboots, and Updates in waves). The box's own
//! commonty-update-now service does it, with every check the timer's update
//! makes; this starts it and follows it to the end
use super::tunnel;
use crate::install::Scratch;
use anyhow::{bail, Context, Result};
use commonty::update::State;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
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
}

/// Start the update and print its log until it ends, or the box restarts
const START: &str = "
echo \"boot $(cat /proc/sys/kernel/random/boot_id)\"
if ! systemctl cat commonty-update-now.service >/dev/null 2>&1; then
  echo missing
  exit 0
fi
since=$(( $(date +%s) + 1 ))
sleep 1
sudo journalctl -f -q -o cat -u commonty-update-now.service --since=@$since &
log=$!
sudo systemctl start commonty-update-now.service
until systemctl show -p ActiveState --value commonty-update-now.service | grep -qxE 'inactive|failed'; do
  sleep 2
done
sleep 1
kill $log
echo \"result $(systemctl show -p Result --value commonty-update-now.service)\"
";

/// How the box is: this boot, its boot check, what it keeps, and what the
/// boot check said this boot
const STATUS: &str = "
echo \"boot $(cat /proc/sys/kernel/random/boot_id)\"
echo \"check $(systemctl show -p ActiveState --value commonty-boot-check.service)\"
echo \"now $(systemctl show -p ActiveState --value commonty-update-now.service)\"
echo \"state $(sudo cat /var/lib/commonty/update/state.json 2>/dev/null | tr -d '\\n')\"
sudo journalctl -b -q -o cat -u commonty-boot-check.service
";

pub fn run(args: &Update) -> Result<()> {
    let remote = Remote::new(args);
    println!("{}: updating now, outside the restart window", args.name);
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
        return finish(args, &started, &remote.status()?);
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
            return Ok(());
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
    Ok(())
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
    println!("{name}: on {}", kept(&status.state));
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
    result: Option<String>,
    /// the box's release has no commonty-update-now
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
            .write_all(START.as_bytes())?;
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
            .write_all(STATUS.as_bytes())?;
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
                     `commonty ssh {name} -- journalctl -u commonty-update-now`"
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
}

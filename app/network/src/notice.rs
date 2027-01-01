//! Says once that the internet has stopped, while all of it goes through home
//! and the box does not answer, also with Commonty closed or locked
//! (docs/design/network-way-out.md). A program of its own beside the service:
//! that one may reach no other program, and this one still speaks when it is
//! the service that died. It is there for as long as the interface is.
use crate::door::{self, Ask};
use crate::drive::carrying::itself;
use crate::way_out;
use commonty_agent::desktop::desktop_env;
use commonty_shared_notify::{computer, Shown, System};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LOOKS: Duration = Duration::from_secs(2);
/// stopped for less than this it is a change of network, and says nothing
const STOPPED: Duration = Duration::from_secs(10);
/// a line that comes and goes does not say it each time
const BETWEEN: Duration = Duration::from_secs(300);
const KEY: &str = "internet-through-home";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Now {
    Goes,
    Away,
    NoDirect,
    /// the service is not there
    Nobody,
}

impl Now {
    // as the service says it; None where it does not answer
    fn of(said: Option<&serde_json::Value>) -> Now {
        match said.map(|s| s["wayOut"]["is"].as_str()) {
            Some(Some("through")) => Now::Goes,
            Some(Some("noDirect")) => Now::NoDirect,
            Some(Some(_)) => Now::Away,
            _ => Now::Nobody,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Now::NoDirect => "This network allows no direct connection to your box at home. Open Commonty to sign in to this Wi-Fi, or to use this connection instead.",
            Now::Nobody => "Internet through home is not running. Open Commonty to start it, or to use this connection instead.",
            Now::Away | Now::Goes => "Your box at home does not answer. Open Commonty to sign in to this Wi-Fi, or to use this connection instead.",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Do {
    Say(Now),
    TakeAway,
}

#[derive(Default)]
struct Watch {
    // since when it is stopped
    since: Option<Duration>,
    last: Option<Duration>,
    shown: bool,
}

impl Watch {
    fn look(&mut self, at: Duration, now: Now) -> Option<Do> {
        if now == Now::Goes {
            self.since = None;
            return std::mem::take(&mut self.shown).then_some(Do::TakeAway);
        }
        let since = *self.since.get_or_insert(at);
        if self.shown || at - since < STOPPED || self.last.is_some_and(|l| at - l < BETWEEN) {
            return None;
        }
        (self.shown, self.last) = (true, Some(at));
        Some(Do::Say(now))
    }
}

fn env() -> Vec<(String, String)> {
    desktop_env(std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))).0
}

// a program of its own in the person's session, which outlives what began it
fn starts(options: &[&str], args: &[&std::ffi::OsStr]) {
    use std::os::unix::process::CommandExt;
    let Ok(exe) = itself() else { return };
    let mut c = Command::new("systemd-run");
    c.args(["--user", "--scope", "--quiet", "--collect"]).args(options).arg(exe).args(args);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).env_clear().envs(env());
    match crate::limits::hands_nothing_on(&mut c).spawn() {
        Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
        Err(e) => eprintln!("network-notice: {e}"),
    }
}

// a press opens Commonty: a second start brings the first one forward
fn opens() {
    starts(&[], &[]);
}

/// The program's own start, by its argument after `network-notice`: where the
/// service answers
pub fn started(args: &[String]) -> Result<(), String> {
    let [socket] = args else { return Err("network-notice <socket>".into()) };
    let (began, mut watch) = (Instant::now(), Watch::default());
    let mut desk: Option<Box<dyn System>> = None;
    while way_out::on() {
        let said = door::ask(Path::new(socket), &Ask::State).ok().and_then(|r| r.ok());
        match watch.look(began.elapsed(), Now::of(said.as_ref())) {
            Some(Do::Say(now)) => {
                desk = desk.or_else(|| computer(Arc::new(|_: &str| opens())));
                if let Some(d) = &mut desk {
                    d.show(&Shown { key: KEY.into(), app: "network", name: "Commonty".into(), title: "Internet is stopped".into(), text: now.words().into() });
                }
            }
            Some(Do::TakeAway) => took(&mut desk),
            None => {}
        }
        std::thread::sleep(LOOKS);
    }
    took(&mut desk);
    Ok(())
}

fn took(desk: &mut Option<Box<dyn System>>) {
    if let Some(d) = desk {
        d.take(&[KEY.into()]);
    }
}

/// Begun by the app; one that is there already stays, as its unit has one name
pub(crate) fn begin(socket: &Path) {
    starts(&["--unit", "commonty-internet-notice"], &["network-notice".as_ref(), socket.as_os_str()]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn a_stop_is_said_once_and_taken_away_when_it_goes_again() {
        let mut w = Watch::default();
        assert_eq!(w.look(at(0), Now::Goes), None);
        // a change of network
        assert_eq!(w.look(at(2), Now::Away), None);
        assert_eq!(w.look(at(11), Now::Away), None);
        assert_eq!(w.look(at(12), Now::Goes), None);
        assert_eq!(w.look(at(14), Now::Away), None);
        assert_eq!(w.look(at(24), Now::NoDirect), Some(Do::Say(Now::NoDirect)));
        for s in [26, 400, 4000] {
            assert_eq!(w.look(at(s), Now::Away), None, "once");
        }
        assert_eq!(w.look(at(4002), Now::Goes), Some(Do::TakeAway));
        assert_eq!(w.look(at(4004), Now::Goes), None);
    }

    #[test]
    fn a_line_that_comes_and_goes_waits_with_the_next_one() {
        let mut w = Watch::default();
        w.look(at(0), Now::Away);
        assert_eq!(w.look(at(10), Now::Away), Some(Do::Say(Now::Away)));
        w.look(at(12), Now::Goes);
        w.look(at(14), Now::Nobody);
        assert_eq!(w.look(at(100), Now::Nobody), None);
        // later, not never
        assert_eq!(w.look(at(310), Now::Nobody), Some(Do::Say(Now::Nobody)));
    }

    #[test]
    fn what_the_service_says_is_told_apart_from_no_service() {
        for (is, now) in [("through", Now::Goes), ("noDirect", Now::NoDirect), ("trying", Now::Away), ("notHere", Now::Away)] {
            assert_eq!(Now::of(Some(&json!({ "wayOut": { "is": is } }))), now);
        }
        assert_eq!(Now::of(Some(&json!({}))), Now::Nobody);
        assert_eq!(Now::of(None), Now::Nobody);
    }
}

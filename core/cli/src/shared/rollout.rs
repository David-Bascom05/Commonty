//! Whether this box may start a release yet: the alerts service knows which
//! wave the box is in and how the waves before it are (docs/design/os.md,
//! Updates in waves; workers/alerts). It reads the first wave from the release
//! as the admin signed it, so the question carries that, signed by the box
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

/// The longest the box goes without asking again, whatever it was told: two
/// waves' days
pub const LONGEST_WAIT: u64 = 2 * 24 * 60 * 60;

#[derive(Deserialize, Debug, PartialEq)]
pub struct Answer {
    pub go: bool,
    /// what it waits for
    #[serde(default)]
    pub why: String,
    /// when asking again could change the answer (Unix seconds)
    #[serde(default)]
    pub after: Option<u64>,
}

/// What the box was last told to wait for, kept so it does not ask again
/// before the answer can change
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Wait {
    pub counter: u64,
    pub after: u64,
    pub why: String,
}

impl Wait {
    /// The wait for release `counter` still in force at `now`, if any. One
    /// further off than the longest is not believed: the clock moved
    pub fn load(file: &Path, counter: u64, now: u64) -> Option<Wait> {
        let wait: Wait = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        (wait.counter == counter && now < wait.after && wait.after <= now + LONGEST_WAIT)
            .then_some(wait)
    }

    /// Kept from an answer to wait; nothing is kept for one that did not say
    /// until when
    pub fn save(file: &Path, counter: u64, answer: &Answer, now: u64) -> Result<()> {
        match answer.after {
            Some(after) if !answer.go && after > now => {
                let wait = Wait {
                    counter,
                    after: after.min(now + LONGEST_WAIT),
                    why: answer.why.clone(),
                };
                fs::write(file, serde_json::to_vec(&wait)?)?;
            }
            _ => {
                let _ = fs::remove_file(file);
            }
        }
        Ok(())
    }
}

/// How many nights a box waits for a service it cannot ask before it restarts
/// into a release it runs already, not told that it is its turn
const NIGHTS: u64 = 3;

/// Whether a box that cannot ask restarts by itself: the first box NIGHTS days
/// after it could not ask for the first time, each other a night later
pub fn alone(file: &Path, counter: u64, now: u64, place: u64) -> bool {
    let kept = match fs::read(file) {
        Ok(b) => serde_json::from_slice::<(u64, u64)>(&b).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(why) => {
            println!("since when the alerts service is away cannot be read ({why})");
            return false;
        }
    };
    let since = match kept {
        Some((c, at)) if c == counter && at <= now => at,
        _ => {
            if let Err(why) = fs::write(file, format!("[{counter},{now}]")) {
                println!("cannot keep since when the alerts service is away ({why})");
            }
            now
        }
    };
    now - since >= (NIGHTS + place) * 24 * 60 * 60
}

/// The night of `name` after the first: its place in `order`, and for a box
/// not listed one of the seven nights after those, by its name
pub fn place(order: &[String], name: &str) -> u64 {
    order.iter().position(|n| n == name).unwrap_or_else(|| {
        order.len() + name.bytes().fold(0usize, |h, b| (h * 31 + usize::from(b)) % 7)
    }) as u64
}

/// Ask through `asker`, a command the release file and its signature are
/// handed to, which signs the question with the box's TPM key and prints the
/// service's answer (os/base/updates/ask.sh). `turn`: only whether this box
/// may restart now, whatever that release's wave
pub fn ask(asker: &str, release: &Path, signature: &Path, turn: bool) -> Result<Answer> {
    let out = Command::new("sh")
        .args(["-c", &format!("{asker} \"$0\" \"$1\" \"$2\"")])
        .arg(release)
        .arg(signature)
        .arg(if turn { "turn" } else { "" })
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .context("asking the alerts service")?;
    if !out.status.success() {
        bail!("the alerts service did not answer ({})", out.status);
    }
    read(&out.stdout)
}

fn read(answer: &[u8]) -> Result<Answer> {
    let mut a: Answer = serde_json::from_slice(answer).context("the alerts service's answer")?;
    // it is printed to the log: plain characters, and not many
    a.why = a
        .why
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect();
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_go_or_wait_and_why() {
        assert_eq!(
            read(br#"{"go":false,"why":"waiting for a\u001b[2J"}"#).unwrap(),
            Answer {
                go: false,
                why: "waiting for a[2J".into(),
                after: None,
            }
        );
        assert_eq!(
            read(br#"{"go":false,"why":"w","after":100}"#)
                .unwrap()
                .after,
            Some(100)
        );
        assert!(read(br#"{"go":true}"#).unwrap().go);
        assert!(read(b"<html>").is_err());
    }

    #[test]
    fn the_asker_is_told_when_only_the_turn_is_asked() {
        let asker = r#"f() { printf '{"go":true,"why":"%s %s %s"}' "$1" "$2" "$3"; }; f"#;
        let ask = |turn| ask(asker, Path::new("r"), Path::new("s"), turn).unwrap().why;
        assert_eq!(ask(true), "r s turn");
        assert_eq!(ask(false), "r s ");
    }

    #[test]
    fn a_box_that_cannot_ask_goes_by_itself_on_a_night_of_its_own() {
        let dir = std::env::temp_dir().join(format!("commonty-away-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let order: Vec<String> = ["a", "b"].map(String::from).to_vec();
        let day = 24 * 60 * 60;
        let mut nights = vec![];
        for name in ["a", "b", "x"] {
            let file = dir.join(name);
            nights.push((0..20).find(|n| alone(&file, 5, 1_000 + n * day, place(&order, name))).unwrap());
        }
        assert_eq!(&nights[..2], &[3, 4]);
        assert!((5..12).contains(&nights[2]));
        // another release, or a clock that went back, counts from anew
        assert!(!alone(&dir.join("a"), 6, 1_000 + 30 * day, 0));
        assert!(!alone(&dir.join("a"), 6, 1_000, 0));
        // kept, but not to be read (a folder in its place): not by itself
        fs::create_dir(dir.join("c")).unwrap();
        assert!(!alone(&dir.join("c"), 5, 1_000 + 30 * day, 0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_wait_holds_only_for_its_release_until_its_time() {
        let dir = std::env::temp_dir().join(format!("commonty-wait-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("rollout-wait.json");
        let wait = |after| Answer {
            go: false,
            why: "w".into(),
            after,
        };
        Wait::save(&file, 5, &wait(Some(1_100)), 1_000).unwrap();
        assert_eq!(Wait::load(&file, 5, 1_050).unwrap().after, 1_100);
        assert!(Wait::load(&file, 6, 1_050).is_none());
        assert!(Wait::load(&file, 5, 1_100).is_none());
        // never longer than the longest, and gone once told to go
        Wait::save(&file, 5, &wait(Some(u64::MAX)), 1_000).unwrap();
        assert_eq!(
            Wait::load(&file, 5, 1_001).unwrap().after,
            1_000 + LONGEST_WAIT
        );
        Wait::save(
            &file,
            5,
            &Answer {
                go: true,
                why: String::new(),
                after: None,
            },
            1_000,
        )
        .unwrap();
        assert!(!file.exists());
        // a clock that went back does not make a far wait hold
        fs::write(&file, br#"{"counter":5,"after":999999999,"why":"w"}"#).unwrap();
        assert!(Wait::load(&file, 5, 1_000).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}

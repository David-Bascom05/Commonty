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

/// Ask through `asker`, a command the release file and its signature are
/// handed to, which signs the question with the box's TPM key and prints the
/// service's answer (os/base/updates/ask.sh)
pub fn ask(asker: &str, release: &Path, signature: &Path) -> Result<Answer> {
    let out = Command::new("sh")
        .args(["-c", &format!("{asker} \"$0\" \"$1\"")])
        .arg(release)
        .arg(signature)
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

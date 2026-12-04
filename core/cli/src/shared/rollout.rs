//! Whether this box may start a release yet: the alerts service knows how the
//! boxes before it in the release's order are (docs/design/os.md, Update order
//! and reboots; workers/alerts). It reads the order from the release as the
//! admin signed it, so the question carries that, signed by the box
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Deserialize, Debug, PartialEq)]
pub struct Answer {
    pub go: bool,
    /// what it waits for, or which boxes were skipped
    #[serde(default)]
    pub why: String,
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
                why: "waiting for a[2J".into()
            }
        );
        assert!(read(br#"{"go":true}"#).unwrap().go);
        assert!(read(b"<html>").is_err());
    }
}

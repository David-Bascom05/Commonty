//! Whether this box may start a release yet: the alerts service knows how the
//! boxes before it in the release's order are (docs/design/os.md, Update order
//! and reboots; workers/alerts)
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::json;
use std::process::{Command, Stdio};

#[derive(Deserialize, Debug, PartialEq)]
pub struct Answer {
    pub go: bool,
    /// what it waits for, or which boxes were skipped
    #[serde(default)]
    pub why: String,
}

pub fn ask(service: &str, name: &str, counter: u64, before: &[String]) -> Result<Answer> {
    let body = json!({ "box": name, "counter": counter, "before": before }).to_string();
    let out = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--max-time", "20"])
        .args([
            "--header",
            "content-type: application/json",
            "--data-binary",
            "@-",
        ])
        .arg(format!("{service}/api/rollout"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .take()
                .expect("piped")
                .write_all(body.as_bytes())?;
            child.wait_with_output()
        })
        .context("running curl")?;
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

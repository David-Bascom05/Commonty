//! The release log (docs/internal/releases.md, The release log): every OS
//! release, appended in order to one public file, `releases.log` in the
//! release tagged `index`. Each line is an entry and its signature by a
//! release key, and names the line before it by its SHA-256, so the file can
//! only grow at its end.
//!
//! A box takes a release only when the log has it, with the very bytes it
//! downloaded, and only when the log extends the one it saw last: the line it
//! kept is still there, unchanged, and every line after it is signed and
//! chained. A log rewritten, cut short or forked for one box is refused, and
//! counters only go up, so an old release cannot come back as new.
use super::release::{signed_as, LOG_NAMESPACE};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::Command;

pub const LOG: &str = "releases.log";
/// Thousands of releases, a few hundred bytes each
pub const MOST_LOG: u64 = 4 * 1024 * 1024;
const FIRST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub seq: u64,
    /// the SHA-256 of the line before, in hex; zeros for the first
    pub prev: String,
    pub counter: u64,
    /// the SHA-256 of the release's release.json, in hex
    pub release: String,
    pub rev: String,
    pub created: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub entry: Entry,
    /// the signature's armour, as `ssh-keygen -Y sign` wrote it
    pub signature: Vec<u8>,
    pub text: String,
}

impl Line {
    pub fn hash(&self) -> String {
        hex::encode(Sha256::digest(self.text.as_bytes()))
    }
}

/// What a box keeps of the log it last took: its last line
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Head {
    pub seq: u64,
    pub hash: String,
}

fn message(entry: &Entry) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(entry)?)
}

/// Every line, its order, its chain and its counters; no signature yet
pub fn parse(text: &str) -> Result<Vec<Line>> {
    let mut out: Vec<Line> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let (json, sig) = raw
            .split_once('\t')
            .with_context(|| format!("log line {i}: no signature"))?;
        let entry: Entry = serde_json::from_str(json).with_context(|| format!("log line {i}"))?;
        ensure!(
            json.as_bytes() == message(&entry)?,
            "log line {i} is not written as entries are"
        );
        ensure!(
            entry.seq == i as u64,
            "log line {i} says it is {}",
            entry.seq
        );
        let prev = out.last().map_or(FIRST.to_string(), Line::hash);
        ensure!(
            entry.prev == prev,
            "log line {i} does not follow the line before it"
        );
        if let Some(last) = out.last() {
            ensure!(
                entry.counter > last.entry.counter,
                "log line {i} goes back to release {}",
                entry.counter
            );
        }
        ensure!(
            entry.release.len() == 64 && entry.release.bytes().all(|b| b.is_ascii_hexdigit()),
            "log line {i}: not a digest"
        );
        let signature = B64
            .decode(sig)
            .with_context(|| format!("log line {i}: signature"))?;
        out.push(Line {
            entry,
            signature,
            text: raw.to_string(),
        });
    }
    Ok(out)
}

/// Each line from `from` on was signed by a release key
pub fn check_signatures(lines: &[Line], from: usize, signers: &Path, work: &Path) -> Result<()> {
    let file = work.join("log-entry.sig");
    for line in lines.iter().skip(from) {
        fs::write(&file, &line.signature)?;
        signed_as(&message(&line.entry)?, &file, signers, LOG_NAMESPACE).with_context(|| {
            format!("log line {} is not signed by a release key", line.entry.seq)
        })?;
    }
    Ok(())
}

/// The log grows from what the box saw: its kept line is there unchanged
pub fn extends(lines: &[Line], head: Option<&Head>) -> Result<()> {
    if let Some(head) = head {
        let Some(line) = lines.get(head.seq as usize) else {
            bail!(
                "the release log is shorter than the one this box saw (line {}): refused",
                head.seq
            )
        };
        ensure!(
            line.hash() == head.hash,
            "the release log was rewritten at line {}: refused",
            head.seq
        );
    }
    Ok(())
}

/// The log names this release, with these bytes
pub fn has(lines: &[Line], counter: u64, release: &[u8]) -> Result<()> {
    let digest = hex::encode(Sha256::digest(release));
    match lines.iter().find(|l| l.entry.counter == counter) {
        Some(l) if l.entry.release == digest => Ok(()),
        Some(_) => bail!("the release log has other bytes for release {counter}: refused"),
        None => bail!("release {counter} is not in the release log: refused"),
    }
}

/// The new line for `release`, signed with `key`
pub fn append(
    lines: &[Line],
    counter: u64,
    release: &[u8],
    rev: &str,
    created: u64,
    key: &Path,
    work: &Path,
) -> Result<String> {
    if let Some(last) = lines.last() {
        if last.entry.counter == counter {
            has(lines, counter, release)?;
            return Ok(String::new());
        }
        ensure!(
            counter > last.entry.counter,
            "the release log already goes to release {}",
            last.entry.counter
        );
    }
    let entry = Entry {
        seq: lines.len() as u64,
        prev: lines.last().map_or(FIRST.to_string(), Line::hash),
        counter,
        release: hex::encode(Sha256::digest(release)),
        rev: rev.to_string(),
        created,
    };
    let file = work.join("log-entry");
    let _ = fs::remove_file(work.join("log-entry.sig"));
    fs::write(&file, message(&entry)?)?;
    let status = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-n", LOG_NAMESPACE, "-f"])
        .arg(key)
        .arg(&file)
        .status()
        .context("running ssh-keygen")?;
    ensure!(status.success(), "signing the log entry failed");
    let sig = fs::read(work.join("log-entry.sig"))?;
    Ok(format!(
        "{}\t{}\n",
        String::from_utf8(message(&entry)?)?,
        B64.encode(sig)
    ))
}

/// A box's check: `text` is the log it downloaded, `head_file` keeps what it
/// saw last. The head moves on only once every new line checked out
pub fn admit(
    text: &str,
    head_file: &Path,
    counter: u64,
    release: &[u8],
    signers: &Path,
    work: &Path,
) -> Result<()> {
    let lines = parse(text)?;
    let head: Option<Head> = match fs::read(head_file) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).context("the kept release log head")?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    extends(&lines, head.as_ref())?;
    check_signatures(
        &lines,
        head.as_ref().map_or(0, |h| h.seq as usize + 1),
        signers,
        work,
    )?;
    has(&lines, counter, release)?;
    let last = lines.last().context("an empty release log")?;
    let new = Head {
        seq: last.entry.seq,
        hash: last.hash(),
    };
    if head.as_ref() != Some(&new) {
        let tmp = head_file.with_extension("new");
        fs::write(&tmp, serde_json::to_vec(&new)?)?;
        fs::rename(&tmp, head_file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::release::allowed_signers;
    use super::*;

    struct Keys {
        dir: tempfile::TempDir,
    }

    impl Keys {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for name in ["key", "other"] {
                let ok = Command::new("ssh-keygen")
                    .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                    .arg(dir.path().join(name))
                    .status()
                    .unwrap();
                assert!(ok.success());
            }
            let public = fs::read_to_string(dir.path().join("key.pub")).unwrap();
            fs::write(
                dir.path().join("signers"),
                allowed_signers(&[public.trim().into()]),
            )
            .unwrap();
            Keys { dir }
        }
        fn key(&self) -> std::path::PathBuf {
            self.dir.path().join("key")
        }
        fn signers(&self) -> std::path::PathBuf {
            self.dir.path().join("signers")
        }
        fn log(&self, counters: &[u64]) -> String {
            let mut text = String::new();
            for c in counters {
                let lines = parse(&text).unwrap();
                text += &append(
                    &lines,
                    *c,
                    format!("release {c}").as_bytes(),
                    &"a".repeat(40),
                    1,
                    &self.key(),
                    self.dir.path(),
                )
                .unwrap();
            }
            text
        }
        fn admit(&self, text: &str, counter: u64) -> Result<()> {
            admit(
                text,
                &self.dir.path().join("head"),
                counter,
                format!("release {counter}").as_bytes(),
                &self.signers(),
                self.dir.path(),
            )
        }
    }

    #[test]
    fn a_box_takes_a_release_the_log_has() {
        let k = Keys::new();
        let log = k.log(&[5, 6]);
        k.admit(&log, 6).unwrap();
        let log = k.log(&[5, 6, 9]);
        k.admit(&log, 9).unwrap();
        // the same log again is fine
        k.admit(&log, 9).unwrap();
    }

    #[test]
    fn a_release_not_in_the_log_or_with_other_bytes_is_refused() {
        let k = Keys::new();
        let log = k.log(&[5, 6]);
        assert!(k
            .admit(&log, 7)
            .unwrap_err()
            .to_string()
            .contains("not in the release log"));
        let e = admit(
            &log,
            &k.dir.path().join("head"),
            6,
            b"other bytes",
            &k.signers(),
            k.dir.path(),
        )
        .unwrap_err();
        assert!(e.to_string().contains("other bytes"), "{e}");
    }

    #[test]
    fn a_rewritten_cut_or_forked_log_is_refused() {
        let k = Keys::new();
        let log = k.log(&[5, 6, 7]);
        k.admit(&log, 7).unwrap();
        // cut short
        let short: String = log.lines().take(2).map(|l| format!("{l}\n")).collect();
        assert!(k
            .admit(&short, 6)
            .unwrap_err()
            .to_string()
            .contains("shorter"));
        // a fork: line 2 is another release 7
        let forked = short.clone()
            + &append(
                &parse(&short).unwrap(),
                7,
                b"evil",
                &"b".repeat(40),
                1,
                &k.key(),
                k.dir.path(),
            )
            .unwrap();
        let e = admit(
            &forked,
            &k.dir.path().join("head"),
            7,
            b"evil",
            &k.signers(),
            k.dir.path(),
        )
        .unwrap_err();
        assert!(e.to_string().contains("rewritten"), "{e}");
    }

    #[test]
    fn a_line_out_of_order_unchained_or_going_back_is_refused() {
        let k = Keys::new();
        let log = k.log(&[5, 6]);
        let lines: Vec<&str> = log.lines().collect();
        assert!(parse(&format!("{}\n{}\n", lines[1], lines[0])).is_err());
        assert!(parse(&format!("{}\n", lines[1])).is_err());
        // a counter that goes back
        let mut text = log.clone();
        text += &append(
            &parse(&log).unwrap(),
            7,
            b"x",
            &"a".repeat(40),
            1,
            &k.key(),
            k.dir.path(),
        )
        .unwrap();
        let mut entry: Entry =
            serde_json::from_str(text.lines().nth(2).unwrap().split('\t').next().unwrap()).unwrap();
        entry.counter = 4;
        let changed = format!(
            "{}{}\t{}\n",
            lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
            serde_json::to_string(&entry).unwrap(),
            text.lines().nth(2).unwrap().split('\t').nth(1).unwrap()
        );
        assert!(parse(&changed)
            .unwrap_err()
            .to_string()
            .contains("goes back"));
        assert!(append(
            &parse(&log).unwrap(),
            3,
            b"x",
            "r",
            1,
            &k.key(),
            k.dir.path()
        )
        .is_err());
    }

    #[test]
    fn a_line_signed_by_another_key_is_refused() {
        let k = Keys::new();
        let log = k.log(&[5]);
        let other = append(
            &parse(&log).unwrap(),
            6,
            b"release 6",
            &"a".repeat(40),
            1,
            &k.dir.path().join("other"),
            k.dir.path(),
        )
        .unwrap();
        assert!(k
            .admit(&(log + &other), 6)
            .unwrap_err()
            .to_string()
            .contains("not signed"));
    }
}

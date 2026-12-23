//! What a box asks of a signed release before it takes it, beyond the
//! signature (docs/design/repository-ci.md, Continuous delivery): that the
//! release log has it, and, for a release CI's key signed, GitHub's build
//! provenance for it. The rules come from fleet.json through the box's own
//! system (/etc/commonty/release-admission.json), never from a release.
use super::provenance::{self, Policy};
use super::release::{self, Place, Release};
use super::releaselog;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

/// The provenance beside a release's release.json
pub const PROVENANCE: &str = "release.json.sigstore.json";
const MOST_PROVENANCE: u64 = 256 * 1024;
/// Where a box keeps the last line of the release log it took
pub const LOG_HEAD: &str = "release-log-head.json";

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Admission {
    /// only releases the release log has
    #[serde(default)]
    pub log: bool,
    /// who may have built a release CI's key signed; none: CI's releases are refused
    #[serde(default)]
    pub provenance: Option<Policy>,
}

pub fn load(path: &Path) -> Result<Admission> {
    serde_json::from_slice(&fs::read(path).with_context(|| format!("reading {}", path.display()))?)
        .with_context(|| path.display().to_string())
}

/// Fails unless the release at `place`, whose signed file is `message` and
/// signature `signature`, may be taken
#[allow(clippy::too_many_arguments)]
pub fn admit(
    rules: &Admission,
    source: &str,
    place: &Place,
    message: &[u8],
    signature: &Path,
    signers: &Path,
    signed: &Release,
    state: &Path,
    get: impl Fn(&str, &Path, u64) -> Result<()>,
) -> Result<()> {
    // only this release's provenance is ever beside it (agent: newest.json.sigstore.json)
    let _ = fs::remove_file(state.join(PROVENANCE));
    if release::signed_as(message, signature, signers, release::NAMESPACE)? == release::CI_SIGNER {
        let Some(policy) = &rules.provenance else {
            bail!("release {} is signed by CI's key, and this box has no rule for CI's releases: refused", signed.counter)
        };
        let file = state.join(PROVENANCE);
        get(
            &format!("{}/{PROVENANCE}", place.base),
            &file,
            MOST_PROVENANCE,
        )
        .with_context(|| format!("release {}: no build provenance: refused", signed.counter))?;
        let digest: [u8; 32] = Sha256::digest(message).into();
        provenance::verify(&fs::read(&file)?, &digest, &signed.rev, policy).with_context(|| {
            format!(
                "release {}: its build provenance does not hold: refused",
                signed.counter
            )
        })?;
    }
    if rules.log {
        if !release::indexed(source) {
            bail!("{source} keeps no release log, and this box takes only logged releases");
        }
        let file = state.join(releaselog::LOG);
        get(
            &release::fresh(&log_url(source)),
            &file,
            releaselog::MOST_LOG,
        )
        .with_context(|| format!("{source}: no release log: refused"))?;
        let text = String::from_utf8(fs::read(&file)?).context("the release log is not text")?;
        releaselog::admit(
            &text,
            &state.join(LOG_HEAD),
            signed.counter,
            message,
            signers,
            state,
        )?;
    }
    Ok(())
}

pub fn log_url(source: &str) -> String {
    format!(
        "{source}/download/{}/{}",
        release::INDEX_TAG,
        releaselog::LOG
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::process::Command;

    const SOURCE: &str = "https://example.org/a/b/releases";

    struct Setup {
        dir: tempfile::TempDir,
        files: std::cell::RefCell<BTreeMap<String, Vec<u8>>>,
    }

    impl Setup {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for name in ["admin", "ci"] {
                assert!(Command::new("ssh-keygen")
                    .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                    .arg(dir.path().join(name))
                    .status()
                    .unwrap()
                    .success());
            }
            let public = |n: &str| {
                fs::read_to_string(dir.path().join(format!("{n}.pub")))
                    .unwrap()
                    .trim()
                    .to_string()
            };
            fs::write(
                dir.path().join("signers"),
                release::allowed_signers_with(&[public("admin"), public("ci")], &[public("ci")]),
            )
            .unwrap();
            Setup {
                dir,
                files: Default::default(),
            }
        }
        fn path(&self, n: &str) -> std::path::PathBuf {
            self.dir.path().join(n)
        }
        /// release `counter` signed by `who`: its bytes, and where its signature is
        fn signed(&self, counter: u64, who: &str) -> (Vec<u8>, std::path::PathBuf, Release) {
            let r = Release {
                counter,
                rev: "a".repeat(40),
                created: 1,
                boxes: Default::default(),
                order: vec![],
                urgent: false,
                rollback: None,
            };
            let bytes = serde_json::to_vec(&r).unwrap();
            let file = self.path(&format!("release-{counter}-{who}.json"));
            fs::write(&file, &bytes).unwrap();
            // signing over a signature asks first, on stdin: a test run with
            // one left open would wait for ever
            let _ = fs::remove_file(self.path(&format!("release-{counter}-{who}.json.sig")));
            assert!(Command::new("ssh-keygen")
                .args(["-Y", "sign", "-n", release::NAMESPACE, "-f"])
                .arg(self.path(who))
                .arg(&file)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success());
            (
                bytes,
                std::path::PathBuf::from(format!("{}.sig", file.display())),
                r,
            )
        }
        fn get(&self) -> impl Fn(&str, &Path, u64) -> Result<()> + '_ {
            move |url: &str, to: &Path, _| {
                let url = url.split('?').next().unwrap();
                match self.files.borrow().get(url) {
                    Some(b) => Ok(fs::write(to, b)?),
                    None => bail!("{url}: 404"),
                }
            }
        }
        fn admit(&self, rules: &Admission, who: &str, counter: u64) -> Result<()> {
            let (bytes, sig, r) = self.signed(counter, who);
            let place = Place {
                base: format!("{SOURCE}/download/v0.{counter}"),
                counter: Some(counter),
            };
            admit(
                rules,
                SOURCE,
                &place,
                &bytes,
                &sig,
                &self.path("signers"),
                &r,
                self.dir.path(),
                self.get(),
            )
        }
        fn log(&self, counters: &[(u64, &str)]) {
            let mut text = String::new();
            for (c, who) in counters {
                let (bytes, _, _) = self.signed(*c, who);
                let lines = releaselog::parse(&text).unwrap();
                text += &releaselog::append(
                    &lines,
                    *c,
                    &bytes,
                    &"a".repeat(40),
                    1,
                    &self.path("admin"),
                    self.dir.path(),
                )
                .unwrap();
            }
            self.files
                .borrow_mut()
                .insert(log_url(SOURCE), text.into_bytes());
        }
    }

    fn policy() -> Policy {
        serde_json::from_value(serde_json::json!({
            "keys": [], "issuer": "https://token.actions.githubusercontent.com",
            "workflow": "https://github.com/a/b/.github/workflows/release.yml",
            "repository": "https://github.com/a/b", "ref": "refs/heads/main", "triggers": ["schedule"],
            "environment": "release",
            "trust": serde_json::from_str::<serde_json::Value>(provenance::testdata::SIGSTORE_TRUST).unwrap(),
        }))
        .unwrap()
    }

    #[test]
    fn a_persons_release_needs_no_provenance() {
        let s = Setup::new();
        s.admit(&Admission::default(), "admin", 5).unwrap();
    }

    #[test]
    fn a_stolen_ci_key_alone_gets_nothing_taken() {
        let s = Setup::new();
        // no rule for CI's releases at all
        let e = s.admit(&Admission::default(), "ci", 5).unwrap_err();
        assert!(e.to_string().contains("no rule for CI"), "{e:#}");
        // a rule, and no provenance beside the release
        let rules = Admission {
            log: false,
            provenance: Some(policy()),
        };
        let e = s.admit(&rules, "ci", 5).unwrap_err();
        assert!(format!("{e:#}").contains("no build provenance"), "{e:#}");
        // provenance, but of someone else's build (GitHub's CLI's, real)
        s.files.borrow_mut().insert(
            format!("{SOURCE}/download/v0.5/{PROVENANCE}"),
            provenance::testdata::GH_CLI_BUNDLE.as_bytes().to_vec(),
        );
        let e = s.admit(&rules, "ci", 5).unwrap_err();
        assert!(format!("{e:#}").contains("does not hold"), "{e:#}");
    }

    #[test]
    fn only_a_logged_release_is_taken_once_the_log_is_on() {
        let s = Setup::new();
        let rules = Admission {
            log: true,
            provenance: None,
        };
        // no log published
        assert!(s.admit(&rules, "admin", 5).is_err());
        s.log(&[(4, "admin"), (5, "admin")]);
        s.admit(&rules, "admin", 5).unwrap();
        // 6 was signed, and published, but never logged
        assert!(format!("{:#}", s.admit(&rules, "admin", 6).unwrap_err())
            .contains("not in the release log"));
        // a source with no index keeps no log
        let (bytes, sig, r) = s.signed(5, "admin");
        let place = Place {
            base: "https://example.org/flat".into(),
            counter: None,
        };
        assert!(admit(
            &rules,
            "https://example.org/flat",
            &place,
            &bytes,
            &sig,
            &s.path("signers"),
            &r,
            s.dir.path(),
            s.get()
        )
        .is_err());
    }

    #[test]
    fn a_log_rolled_back_under_a_box_is_refused() {
        let s = Setup::new();
        let rules = Admission {
            log: true,
            provenance: None,
        };
        s.log(&[(4, "admin"), (5, "admin"), (6, "admin")]);
        s.admit(&rules, "admin", 6).unwrap();
        // the same log, served cut back to 5
        s.log(&[(4, "admin"), (5, "admin")]);
        assert!(format!("{:#}", s.admit(&rules, "admin", 5).unwrap_err()).contains("shorter"));
    }
}

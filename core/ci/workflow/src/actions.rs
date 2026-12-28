// `uses:` (docs/design/ci.md, Actions). `owner/repo[/path]@ref` names a
// Commonty repository first; when there is none, GitHub's, copied into
// Commonty on first use and pinned to the exact commit. `github.com/...`
// names GitHub explicitly. Every pin is in the repository's action lock, a
// signed record: a pin changes only by a newer lock record naming the commit
// it replaces, so an update is always visible, never taken silently.
//
// In the job's VM the engine clones `https://github.com/<owner>/<repo>.git`
// itself; git's `url.<base>.insteadOf` sends each pinned action to its
// Commonty copy, and `uses:` is rewritten to the pinned commit, so the
// engine (unmodified) runs exactly the locked code.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use yaml_serde::Value;
use std::collections::BTreeMap;

const LOCK_DOMAIN: &[u8] = b"commonty/ci/action-lock/v1\0";
pub const CORE_OWNER: &str = "commonty";
/// GitHub's own actions that cannot work here as they are (they talk to
/// github.com), answered by Commonty's core actions (core/ci/actions), at
/// their default branch's commit
pub const CORE: &[(&str, &str, &str)] = &[("actions", "checkout", "checkout")];
pub const SERVER: &str = "https://git.commonty.org";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Uses {
    /// `./path`: in the repository itself
    Local(String),
    /// `docker://image@sha256:...`
    Docker(String),
    Remote { github: bool, owner: String, repo: String, path: String, reference: String },
}

fn part_ok(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 100
        && p != "."
        && p != ".."
        && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn parse(uses: &str) -> Result<Uses, String> {
    if uses.contains("${{") {
        return Err("uses: cannot be an expression".into());
    }
    if let Some(local) = uses.strip_prefix("./") {
        return Ok(Uses::Local(local.into()));
    }
    if let Some(image) = uses.strip_prefix("docker://") {
        return Ok(Uses::Docker(image.into()));
    }
    let (name, reference) = uses.rsplit_once('@').ok_or_else(|| format!("{uses}: needs @ref"))?;
    let (github, name) = match name.strip_prefix("github.com/") {
        Some(rest) => (true, rest),
        None => (false, name),
    };
    let mut parts = name.split('/');
    let owner = parts.next().unwrap_or_default();
    let repo = parts.next().unwrap_or_default();
    let path: Vec<&str> = parts.collect();
    if !part_ok(owner) || !part_ok(repo) || !path.iter().all(|p| part_ok(p)) {
        return Err(format!("{uses}: not owner/repo[/path]@ref"));
    }
    if reference.is_empty() || reference.len() > 255 || reference.contains(char::is_whitespace) || reference.contains("..") {
        return Err(format!("{uses}: bad ref"));
    }
    Ok(Uses::Remote { github, owner: owner.into(), repo: repo.into(), path: path.join("/"), reference: reference.into() })
}

/// Every `uses:` of a workflow file's bytes
pub fn all_of(bytes: &[u8]) -> Result<Vec<String>, String> {
    yaml_serde::from_slice::<Value>(bytes).map(|d| all(&d)).map_err(|e| e.to_string())
}

/// GitHub's actions the engine in the job's VM carries out itself whatever
/// version is named, never fetching their code (docs/design/ci.md, Actions)
const ENGINES: &[&str] = &["checkout", "upload-artifact", "download-artifact", "cache"];

/// Whether the engine does this step itself: nothing of it is copied or
/// pinned. Its checkout leaves the job's own commit; another repository's is
/// Commonty's own action's work.
fn engines_own(step: &yaml_serde::Mapping, uses: &str) -> bool {
    let Ok(Uses::Remote { owner, repo, .. }) = parse(uses) else { return false };
    let other = step.get("with").and_then(|w| w.get("repository")).is_some();
    owner == "actions" && ENGINES.contains(&repo.as_str()) && !(repo == "checkout" && other)
}

/// Every `uses:` in a workflow that needs a pin, steps' and jobs' (reusable
/// workflows).
pub fn all(document: &Value) -> Vec<String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Mapping(m) => {
                for (k, v) in m {
                    if k.as_str() == Some("uses") {
                        if let Some(s) = v.as_str().filter(|s| !engines_own(m, s)) {
                            out.push(s.into());
                        }
                    }
                    walk(v, out);
                }
            }
            Value::Sequence(items) => items.iter().for_each(|i| walk(i, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(document, &mut out);
    out.sort();
    out.dedup();
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// a repository on Commonty, by its owner's username
    Commonty,
    /// GitHub's, copied into Commonty at `copy` (owner/repo)
    GitHub { copy: String },
    /// answered by Commonty's core action of this name
    Core(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub owner: String,
    pub repo: String,
    pub reference: String,
    pub source: Source,
    pub commit: String,
    /// the commit this pin replaced, when it is an update
    pub replaces: Option<String>,
}

impl Pin {
    pub fn clone_url(&self) -> String {
        let at = match &self.source {
            Source::Commonty => format!("{}/{}", self.owner, self.repo),
            Source::GitHub { copy } => copy.clone(),
            Source::Core(name) => format!("{CORE_OWNER}/{name}"),
        };
        format!("{SERVER}/{at}.git")
    }
}

fn commit_ok(c: &str) -> bool {
    c.len() == 40 && c.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub account: [u8; 32],
    pub repository: String,
    pub seq: u64,
    /// keyed by "[github.com/]owner/repo@ref"
    pub pins: BTreeMap<String, Pin>,
    pub signer: [u8; 32],
    pub sig: String,
}

pub fn key(github: bool, owner: &str, repo: &str, reference: &str) -> String {
    format!("{}{owner}/{repo}@{reference}", if github { "github.com/" } else { "" })
}

impl Lock {
    pub fn empty(account: [u8; 32], repository: &str) -> Lock {
        Lock { account, repository: repository.into(), seq: 0, pins: BTreeMap::new(), signer: [0; 32], sig: String::new() }
    }

    fn message(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.sig.clear();
        let mut m = LOCK_DOMAIN.to_vec();
        m.extend_from_slice(&serde_json::to_vec(&unsigned).unwrap_or_default());
        m
    }

    pub fn sign(self, device: &SigningKey) -> Lock {
        self.sign_by(device.verifying_key().to_bytes(), &|m| device.sign(m).to_bytes())
    }

    /// Signed by a key held elsewhere (the device's key in the app)
    pub fn sign_by(mut self, public: [u8; 32], sign: &dyn Fn(&[u8]) -> [u8; 64]) -> Lock {
        self.signer = public;
        self.sig.clear();
        self.sig = hex::encode(sign(&self.message()));
        self
    }

    /// Every pin an exact commit, kept under its own key
    pub fn shape_ok(&self) -> bool {
        self.pins.iter().all(|(k, p)| {
            commit_ok(&p.commit)
                && p.replaces.as_deref().is_none_or(commit_ok)
                && (*k == key(false, &p.owner, &p.repo, &p.reference) || *k == key(true, &p.owner, &p.repo, &p.reference))
        })
    }

    pub fn verify(&self) -> bool {
        let Ok(sig) = hex::decode(&self.sig) else { return false };
        let Ok(sig) = Signature::from_slice(&sig) else { return false };
        self.pins.values().all(|p| commit_ok(&p.commit) && p.replaces.as_deref().is_none_or(commit_ok))
            && VerifyingKey::from_bytes(&self.signer).is_ok_and(|k| k.verify_strict(&self.message(), &sig).is_ok())
    }

    /// The next lock with `pin` added or moved. A new pin needs no
    /// `replaces`; moving one must name the commit it replaces.
    pub fn with(&self, github: bool, pin: Pin) -> Result<Lock, String> {
        if !commit_ok(&pin.commit) {
            return Err("a pin is an exact commit".into());
        }
        let k = key(github, &pin.owner, &pin.repo, &pin.reference);
        match (self.pins.get(&k), &pin.replaces) {
            (None, None) => {}
            (Some(old), Some(r)) if &old.commit == r && old.commit != pin.commit => {}
            _ => return Err(format!("{k}: an update must name the commit it replaces")),
        }
        let mut next = self.clone();
        next.seq += 1;
        next.pins.insert(k, pin);
        Ok(next)
    }

    /// The next lock with the pin of `key` moved to `commit`, naming the
    /// commit it replaces: an update the person took
    pub fn moved(&self, key: &str, commit: &str) -> Result<Lock, String> {
        let old = self.pins.get(key).ok_or_else(|| format!("{key} is not pinned"))?;
        let pin = Pin { commit: commit.into(), replaces: Some(old.commit.clone()), ..old.clone() };
        self.with(key.starts_with("github.com/"), pin)
    }
}

/// The Commonty repository a GitHub action is copied into, in the importing
/// member's own account: `github--<owner>--<repo>`, lowercase (GitHub's
/// names are not case sensitive, and an owner never holds "--")
pub fn copy_name(owner: &str, repo: &str) -> Option<String> {
    let name = format!("github--{}--{}", owner.to_ascii_lowercase(), repo.to_ascii_lowercase());
    let ok = name.len() <= 100
        && !owner.contains("--")
        && !name.ends_with(".git")
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'));
    ok.then_some(name)
}

/// Proof 10's rule, checked between two lock records: every pin the older
/// one had is in the newer one at the same commit, or moved by an update
/// naming the commit it replaced.
pub fn visible_change(older: &Lock, newer: &Lock) -> bool {
    fn bytes(c: &str) -> Option<commonty_ci_core::pins::Commit> {
        hex::decode(c).ok()?.try_into().ok()
    }
    newer.seq > older.seq
        && older.pins.iter().all(|(k, old)| {
            let Some(o) = bytes(&old.commit) else { return false };
            let new = newer.pins.get(k);
            let n = match new {
                Some(p) => match bytes(&p.commit) {
                    Some(b) => Some(b),
                    None => return false,
                },
                None => None,
            };
            let r = match new.and_then(|p| p.replaces.as_deref()) {
                Some(text) => match bytes(text) {
                    Some(b) => Some(b),
                    None => return false,
                },
                None => None,
            };
            commonty_ci_core::pins::pin_step(Some(o), n, r)
        })
}

/// What resolving needs to know: whether a Commonty repository answers to
/// owner/repo, and which commit a ref names there or on GitHub.
pub trait Resolver {
    /// the commit `reference` names in Commonty's owner/repo; None when
    /// there is no such repository or ref, an error when it cannot be told
    fn commonty(&mut self, owner: &str, repo: &str, reference: &str) -> Result<Option<String>, String>;
    /// copy GitHub's owner/repo into Commonty; the copy's owner/repo and
    /// the commit `reference` names
    fn import(&mut self, owner: &str, repo: &str, reference: &str) -> Result<(String, String), String>;
}

/// Pins for every remote `uses:` not yet pinned; pinned ones stay as they
/// are (updates are offered separately and taken only with `Lock::with`).
pub fn resolve(lock: &Lock, uses: &[String], resolver: &mut dyn Resolver) -> Result<Lock, String> {
    let mut next = lock.clone();
    for u in uses {
        let Uses::Remote { github, owner, repo, reference, .. } = parse(u)? else { continue };
        let k = key(github, &owner, &repo, &reference);
        if next.pins.contains_key(&k) {
            continue;
        }
        let core = CORE.iter().find(|(o, r, _)| !github && *o == owner && *r == repo).map(|(_, _, c)| *c);
        if let Some(core) = core {
            let commit = resolver
                .commonty(CORE_OWNER, core, "main")?
                .ok_or_else(|| format!("Commonty's core action {CORE_OWNER}/{core} is not reachable"))?;
            next = next.with(false, Pin { owner: owner.clone(), repo: repo.clone(), reference: reference.clone(), source: Source::Core(core.into()), commit, replaces: None })?;
            continue;
        }
        let commonty = if github { None } else { resolver.commonty(&owner, &repo, &reference)? };
        let pin = match commonty {
            Some(commit) => Pin { owner: owner.clone(), repo: repo.clone(), reference: reference.clone(), source: Source::Commonty, commit, replaces: None },
            None => {
                let (copy, commit) = resolver.import(&owner, &repo, &reference)?;
                Pin { owner: owner.clone(), repo: repo.clone(), reference: reference.clone(), source: Source::GitHub { copy }, commit, replaces: None }
            }
        };
        next = next.with(github, pin)?;
    }
    Ok(next)
}

/// For the job's VM: each `uses:` rewritten to its pinned commit, and the
/// git config sending GitHub's addresses to the Commonty copies. What the
/// engine does itself names the engine's own commit, `engine`. Any other
/// remote `uses:` with no pin is refused.
pub fn rewrite(document: &mut Value, lock: &Lock, engine: &str) -> Result<Vec<(String, String)>, String> {
    fn walk(v: &mut Value, lock: &Lock, engine: &str, redirects: &mut BTreeMap<String, String>) -> Result<(), String> {
        match v {
            Value::Mapping(m) => {
                let own = m.get("uses").and_then(Value::as_str).is_some_and(|u| engines_own(m, u));
                for (k, v) in m.iter_mut() {
                    if k.as_str() == Some("uses") {
                        if let Some(text) = v.as_str() {
                            if let Uses::Remote { github, owner, repo, path, reference } = parse(text)? {
                                let path = if path.is_empty() { String::new() } else { format!("/{path}") };
                                if own {
                                    *v = Value::String(format!("{owner}/{repo}{path}@{engine}"));
                                    continue;
                                }
                                let pin = lock
                                    .pins
                                    .get(&key(github, &owner, &repo, &reference))
                                    .ok_or_else(|| format!("{text} is not in the action lock"))?;
                                // the engine clones GitHub's address: point it at the copy
                                redirects.insert(format!("https://github.com/{owner}/{repo}.git"), pin.clone_url());
                                *v = Value::String(format!("{owner}/{repo}{path}@{}", pin.commit));
                                continue;
                            }
                        }
                    }
                    walk(v, lock, engine, redirects)?;
                }
            }
            Value::Sequence(items) => {
                for i in items {
                    walk(i, lock, engine, redirects)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut redirects = BTreeMap::new();
    walk(document, lock, engine, &mut redirects)?;
    // git config lines: url.<commonty>.insteadOf <github>
    Ok(redirects.into_iter().map(|(github, commonty)| (format!("url.{commonty}.insteadOf"), github)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Resolver for Fake {
        fn commonty(&mut self, owner: &str, repo: &str, _r: &str) -> Result<Option<String>, String> {
            Ok((owner == CORE_OWNER).then(|| if repo == "checkout" { "d".repeat(40) } else { "c".repeat(40) }))
        }
        fn import(&mut self, owner: &str, repo: &str, _r: &str) -> Result<(String, String), String> {
            Ok((format!("david/github--{owner}--{repo}"), "a".repeat(40)))
        }
    }

    #[test]
    fn parsing() {
        assert_eq!(parse("./.commonty/actions/x").unwrap(), Uses::Local(".commonty/actions/x".into()));
        assert!(matches!(parse("actions/cache/save@v4").unwrap(), Uses::Remote { github: false, ref path, .. } if path == "save"));
        assert!(matches!(parse("github.com/actions/checkout@v4").unwrap(), Uses::Remote { github: true, .. }));
        for bad in ["actions/checkout", "a@v1", "../x/y@v1", "a/b@${{ x }}", "a/b@ v1", "a/../b@v1"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn resolve_commonty_first_then_github_pinned() {
        let doc: Value = yaml_serde::from_str(
            "jobs:\n  a:\n    steps:\n      - uses: commonty/checkout@v1\n      - uses: actions/setup-node@v4\n      - uses: github.com/commonty/checkout@v1\n      - uses: ./local\n",
        )
        .unwrap();
        let lock = resolve(&Lock::empty([7; 32], "tool"), &all(&doc), &mut Fake).unwrap();
        assert_eq!(lock.pins["commonty/checkout@v1"].source, Source::Commonty);
        assert!(matches!(lock.pins["actions/setup-node@v4"].source, Source::GitHub { .. }));
        // named GitHub explicitly: never the Commonty repository
        assert!(matches!(lock.pins["github.com/commonty/checkout@v1"].source, Source::GitHub { .. }));
        let mut run = doc.clone();
        let config = rewrite(&mut run, &lock, "").unwrap();
        let text = yaml_serde::to_string(&run).unwrap();
        assert!(text.contains(&format!("actions/setup-node@{}", "a".repeat(40))));
        assert!(text.contains(&format!("commonty/checkout@{}", "d".repeat(40))));
        assert!(config.contains(&(
            "url.https://git.commonty.org/david/github--actions--setup-node.git.insteadOf".into(),
            "https://github.com/actions/setup-node.git".into()
        )));
        // another repository's checkout, which the engine cannot do
        let core: Value = yaml_serde::from_str("steps: [{uses: actions/checkout@v4, with: {repository: ann/lib}}]").unwrap();
        let lock = resolve(&lock, &all(&core), &mut Fake).unwrap();
        assert_eq!(lock.pins["actions/checkout@v4"].source, Source::Core("checkout".into()));
        let mut run = core.clone();
        let config = rewrite(&mut run, &lock, "").unwrap();
        assert!(yaml_serde::to_string(&run).unwrap().contains(&format!("actions/checkout@{}", "d".repeat(40))));
        assert!(config.contains(&(
            "url.https://git.commonty.org/commonty/checkout.git.insteadOf".into(),
            "https://github.com/actions/checkout.git".into()
        )));
        let mut unknown: Value = yaml_serde::from_str("steps: [{uses: other/x@v1}]").unwrap();
        assert!(rewrite(&mut unknown, &lock, "").is_err());
    }

    /// Commonty's copy of `actions/checkout` is not published, so a workflow
    /// that needed a pin for it would never start: this is the start of nearly
    /// every one, a site's too
    #[test]
    fn what_the_engine_does_itself_is_neither_fetched_nor_pinned() {
        struct Nothing;
        impl Resolver for Nothing {
            fn commonty(&mut self, _: &str, _: &str, _: &str) -> Result<Option<String>, String> {
                Err("asked".into())
            }
            fn import(&mut self, _: &str, _: &str, _: &str) -> Result<(String, String), String> {
                Err("asked".into())
            }
        }
        let text = "jobs: {a: {steps: [{uses: actions/checkout@v4}, {uses: actions/cache@v4, with: {path: x}}, {uses: actions/cache/restore@v4}, {uses: actions/upload-artifact@v4}, {uses: actions/download-artifact@v5}]}}";
        let mut doc: Value = yaml_serde::from_str(text).unwrap();
        let lock = resolve(&Lock::empty([7; 32], "tool"), &all_of(text.as_bytes()).unwrap(), &mut Nothing).unwrap();
        assert!(lock.pins.is_empty());
        let engine = "e".repeat(40);
        assert!(rewrite(&mut doc, &lock, &engine).unwrap().is_empty());
        let out = yaml_serde::to_string(&doc).unwrap();
        for own in ["checkout", "cache", "cache/restore", "upload-artifact", "download-artifact"] {
            assert!(out.contains(&format!("actions/{own}@{engine}")), "{own}\n{out}");
        }
        // no other owner's of the same name, and none by GitHub's address
        for other in ["ann/checkout@v4", "github.com/ann/cache@v4", "actions/setup-node@v4"] {
            let mut doc: Value = yaml_serde::from_str(&format!("steps: [{{uses: {other}}}]")).unwrap();
            assert!(resolve(&lock, &all(&doc), &mut Nothing).is_err(), "{other}");
            assert!(rewrite(&mut doc, &lock, &engine).is_err(), "{other}");
        }
    }

    #[test]
    fn pins_move_only_visibly() {
        let d = SigningKey::from_bytes(&[2; 32]);
        let pin = |commit: &str, replaces: Option<&str>| Pin {
            owner: "actions".into(),
            repo: "checkout".into(),
            reference: "v4".into(),
            source: Source::GitHub { copy: "david/c".into() },
            commit: commit.into(),
            replaces: replaces.map(str::to_string),
        };
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let one = Lock::empty([7; 32], "tool").with(false, pin(&a, None)).unwrap().sign(&d);
        assert!(one.verify());
        // silently moving a pin is refused
        assert!(one.with(false, pin(&b, None)).is_err());
        assert!(one.with(false, pin(&b, Some(&b))).is_err());
        let two = one.with(false, pin(&b, Some(&a))).unwrap().sign(&d);
        assert!(visible_change(&one, &two));
        let mut sneaky = two.clone();
        sneaky.pins.get_mut("actions/checkout@v4").unwrap().replaces = None;
        assert!(!visible_change(&one, &sneaky));
        assert!(!sneaky.verify());
        // taking an update names what it replaces
        let three = two.moved("actions/checkout@v4", &a).unwrap();
        assert_eq!(three.pins["actions/checkout@v4"].replaces.as_deref(), Some(b.as_str()));
        assert!(visible_change(&two, &three));
        assert!(two.moved("actions/checkout@v4", &b).is_err());
        let by = two.clone().sign_by(d.verifying_key().to_bytes(), &|m| d.sign(m).to_bytes());
        assert!(by.verify() && by.sig == two.sig);
    }

    #[test]
    fn copies() {
        assert_eq!(copy_name("Actions", "Setup-Node").as_deref(), Some("github--actions--setup-node"));
        assert_eq!(copy_name("a", "b.c").as_deref(), Some("github--a--b.c"));
        assert!(copy_name("a", "x.git").is_none());
        assert!(copy_name("a", &"r".repeat(100)).is_none());
    }
}

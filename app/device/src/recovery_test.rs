//! "Test my recovery" (Settings, Account; docs/design/storage.md, Testing a
//! restore): some of the account's files brought back from the boxes with the
//! recovery key alone, as a machine that holds nothing would, and compared.
//! It runs behind the window and only reads. The key is held while it runs,
//! never after a lock; the last result stays on this device, sealed
use crate::device::{now, Device};
use crate::sitting::{OfSitting, Sitting};
use commonty_app_core::commands::{RecoveryTestView, TestedView};
use commonty_storage::boxes::{atomic_write, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::crypto;
use commonty_storage::keys::Keys;
use commonty_storage::restore::{restore, Amount, Ask, Fault, Outcome, Report};
use commonty_storage_net::relay_budget::{background, global};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

/// what one test reads of the boxes, at the most: files at random
const SAMPLE: u64 = if cfg!(target_os = "android") { 32_000_000 } else { 64_000_000 };
/// files named that did not come back
const NAMED: usize = 5;
const KEPT: &str = "recovery-test";

#[derive(Clone, Serialize, Deserialize)]
struct Last {
    shown: TestedView,
    // how far each device had come: a later test finds boxes that went back
    devices: BTreeMap<u64, u64>,
}

#[derive(Default)]
struct Tests {
    running: bool,
    // read from the disk once a sitting
    last: Option<Option<Last>>,
}
impl OfSitting for Tests {
    const APP: &'static str = KEPT;
}

/// A box that is asked nothing more once the sitting is over, and never to
/// change anything
struct Until {
    inner: Arc<dyn PieceStore>,
    sitting: Sitting,
}

impl Until {
    fn at(&self) -> io::Result<&dyn PieceStore> {
        if self.sitting.now() { Ok(self.inner.as_ref()) } else { Err(io::Error::other("locked")) }
    }
}

fn reads_only<T>() -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "a test only reads"))
}

impl PieceStore for Until {
    fn put(&self, _: &str, _: &[u8]) -> io::Result<()> {
        reads_only()
    }
    fn delete(&self, _: &str) -> io::Result<()> {
        reads_only()
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.at()?.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.at()?.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.at()?.exists(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.at()?.list(prefix)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.at()?.list_page(prefix, after, limit)
    }
    fn free(&self) -> io::Result<u64> {
        self.at()?.free()
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.at()?.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.at()?.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.at()?.takes_checkpoints()
    }
    commonty_storage::no_retention!();
}

fn not_tested(why: impl Into<String>) -> TestedView {
    TestedView { at: now(), outcome: "notTested".into(), why: Some(why.into()), ..TestedView::default() }
}

fn view(r: &Report) -> TestedView {
    let after = |start: &str| r.lines().iter().filter_map(|l| l.strip_prefix(start)).map(str::to_string).collect();
    TestedView {
        at: now(),
        outcome: match r.outcome() {
            Outcome::Good => "good",
            Outcome::Weakened => "weakened",
            Outcome::Failed => "failed",
            Outcome::Nothing => "nothing",
        }
        .into(),
        why: None,
        files: r.files,
        restored: r.restored,
        bytes: r.restored_bytes,
        not_whole: r.not_whole,
        faults: after("FAULT "),
        failed: r.failed.iter().take(NAMED).map(|p| p.0.clone()).collect(),
        not_proved: after("not proved: "),
    }
}

impl Device {
    /// Begins a test with the recovery key as typed; what it found is in the
    /// status once it is done. One at a time
    pub fn test_recovery(&self, key: &str) -> Result<(), String> {
        let keys = Keys::from_recovery(key).map_err(|_| "that is not a recovery key: check it was typed as written")?;
        let (root, owner) = self.with_client(|c| Ok((c.account().root(), c.account().owner)))?;
        if root != keys.owner() {
            return Err("that is not your current recovery key: if yours is lost, replace it".into());
        }
        let (Some(url), Some(worker)) = (self.cfg.storage_url.clone(), self.cfg.storage_key) else {
            return Err("this app knows no storage service".into());
        };
        self.recovery_checked();
        let sitting = self.this_sitting().ok_or("locked")?;
        self.tests(&sitting);
        if sitting.memory(|t: &mut Tests| std::mem::replace(&mut t.running, true)).ok_or("locked")? {
            return Ok(());
        }
        let begun = self.behind(KEPT, move |s| {
            // however it ends, the next one may begin
            let _done = Done(s.clone());
            let d = s.device();
            let before = d.tests(s).map(|l| l.devices).unwrap_or_default();
            let known = d.with_client(|c| Ok(told(c, before.clone()))).unwrap_or_default();
            let (_, held) = global().counts();
            let (shown, devices) = background(|| tested(s, &keys, &owner, &url, &worker, known));
            let shown = match global().counts().1 > held && shown.faults.iter().any(|f| f.ends_with("does not answer")) {
                true => not_tested("some boxes were not asked, to stay within Cloudflare's daily limit"),
                false => shown,
            };
            let mut seen = before;
            for (device, seq) in devices {
                let at = seen.entry(device).or_default();
                *at = (*at).max(seq);
            }
            d.keep_tested(s, Last { shown, devices: seen });
        });
        if !begun {
            sitting.memory(|t: &mut Tests| t.running = false);
            return Err("the test could not be started".into());
        }
        Ok(())
    }

    pub(crate) fn recovery_test(&self) -> RecoveryTestView {
        let Some(s) = self.this_sitting() else { return RecoveryTestView::default() };
        let last = self.tests(&s).map(|l| l.shown);
        RecoveryTestView { running: s.memory(|t: &mut Tests| t.running).unwrap_or(false), last }
    }

    // the last result, from memory once it was read
    fn tests(&self, s: &Sitting) -> Option<Last> {
        if let Some(Some(last)) = s.memory(|t: &mut Tests| t.last.clone()) {
            return last;
        }
        let read = || {
            let sealed = std::fs::read(self.dir.join(KEPT)).ok()?;
            let plain = self
                .with_client(|c| Ok(c.ring().gens.values().rev().find_map(|k| crypto::open(&k.index, KEPT.as_bytes(), &sealed).ok())))
                .ok()??;
            serde_json::from_slice::<Last>(&plain).ok()
        };
        let last = read();
        // one that ended meanwhile is newer
        s.memory(|t: &mut Tests| t.last.get_or_insert(last).clone()).flatten()
    }

    fn keep_tested(&self, s: &Sitting, last: Last) {
        let sealed = self.with_client(|c| {
            let plain = serde_json::to_vec(&last).map_err(|e| e.to_string())?;
            crypto::seal(&c.ring().current().1.index, KEPT.as_bytes(), &plain).map_err(|e| e.to_string())
        });
        // a sitting that is over leaves nothing
        if s.memory(|t: &mut Tests| t.last = Some(Some(last))).is_none() {
            return;
        }
        if let Err(e) = sealed.and_then(|b| atomic_write(&self.dir, KEPT, &b, None).map_err(|e| e.to_string())) {
            eprintln!("the recovery test's result is kept until the lock only: {e}");
        }
    }
}

struct Done(Sitting);
impl Drop for Done {
    fn drop(&mut self) {
        self.0.memory(|t: &mut Tests| t.running = false);
        self.0.device().tell_page("settings");
    }
}

// How far the boxes must have each device: what a test before found, and what
// this device took in from the others, which came from the boxes. Its own
// last saves may still wait to be sent
fn told(c: &Client, mut before: BTreeMap<u64, u64>) -> BTreeMap<u64, u64> {
    for v in c.cat.index.versions.iter().filter(|v| v.id.device != c.cat.device) {
        let at = before.entry(v.id.device).or_default();
        *at = (*at).max(v.id.seq);
    }
    before
}

fn tested(s: &Sitting, keys: &Keys, owner: &[u8; 32], url: &str, worker: &[u8; 32], known: BTreeMap<u64, u64>) -> (TestedView, BTreeMap<u64, u64>) {
    let mut bare = match commonty_storage_net::bare::find(keys, owner, url, worker, &|| s.now()) {
        Ok(b) => b,
        Err(e) => return (not_tested(format!("the boxes are not found: {e}")), BTreeMap::new()),
    };
    for store in bare.places.values_mut() {
        *store = Arc::new(Until { inner: store.clone(), sitting: s.clone() });
    }
    let at = now();
    let ask = Ask { key: keys, account: Some(*owner), places: &bare.places, known, amount: Amount::Sample { bytes: SAMPLE, seed: at }, now: at };
    match restore(&ask) {
        // what every box lost says nothing of how far they are now
        Ok(r) if r.faults.iter().any(|f| matches!(f, Fault::OldCatalogEverywhere { .. })) => (view(&r), BTreeMap::new()),
        Ok(r) => (view(&r), r.devices),
        Err(stop) => (not_tested(stop.to_string()), BTreeMap::new()),
    }
}

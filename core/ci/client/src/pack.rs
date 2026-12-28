//! What a device leaves with a box so that a run needs no app
//! (docs/design/ci.md, Runs on the box): the pack, with everything the run is
//! made of, and the orders that may follow it. Nothing here is believed
//! because a box's storage held it: each is signed by a device, and a box
//! takes one only after `check`, which starts nothing by itself.
use crate::{digest, subject::Subject, Signed};
use commonty_ci_core::warrant::replaces;
use commonty_ci_workflow::{actions::Lock, context::Context, warrant::{Warrant, AHEAD}};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeSet;
use zeroize::{Zeroize, Zeroizing};

/// The workflows of one event with their contexts
pub const MOST_PACK: usize = 32 << 20;
const PACK: &[u8] = b"commonty/ci/pack/v1\0";
const ORDER: &[u8] = b"commonty/ci/order/v1\0";

/// One workflow file at the run's commit, and what its jobs are told
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flow {
    pub path: String,
    #[serde(with = "crate::b64")]
    pub file: Vec<u8>,
    pub context: Context,
    /// the other jobs stop once one that counts has failed
    pub stop_on_failure: bool,
}

/// The repository at the commit, as a git bundle sealed beside the pack
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub digest: String,
    pub length: u64,
    pub key: [u8; 32],
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub warrant: Warrant,
    /// of the repository's packs of its kind: a later one takes the place of
    /// the one kept
    pub sequence: u64,
    /// what schedules run, until a newer one
    pub standing: bool,
    pub flows: Vec<Flow>,
    pub actions: Option<Lock>,
    /// the environments whose jobs wait until a device lets them in, in
    /// lower case
    pub waits: BTreeSet<String>,
    /// None for a public run: a box reads its source from the repository
    pub source: Option<Source>,
    /// what the run's state, log and results are sealed with; None when they
    /// are public
    pub key: Option<[u8; 32]>,
}

impl Drop for Pack {
    fn drop(&mut self) {
        self.key.zeroize();
        if let Some(s) = &mut self.source {
            s.key.zeroize();
        }
    }
}

/// What a device may ask of a run that is under way or over
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Ask {
    Stop,
    RunAgain,
    RunFailedAgain,
    /// the jobs that wait for this environment may go on
    Environment(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub repository: String,
    /// the run's, as its warrant has it
    pub run: String,
    /// of this run's orders
    pub sequence: u64,
    pub ask: Ask,
    pub signer: [u8; 32],
}

/// The box that is asked, and what it knows by itself
pub struct Here<'a> {
    /// its signing key (hex)
    pub this_box: &'a str,
    /// its owner is the repository's
    pub own_box: bool,
    pub now: u64,
    /// the number of the pack or order it has: none, 0
    pub kept: u64,
    /// whether a key is a device the repository's owner lets start runs now,
    /// by the account's chain
    pub counts: &'a dyn Fn(&[u8; 32]) -> bool,
}

fn signed<T: Serialize>(domain: &[u8], value: &T, device: &dyn Subject) -> Result<Zeroizing<Vec<u8>>, String> {
    let payload = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let mut message = Zeroizing::new(domain.to_vec());
    message.extend_from_slice(&payload);
    let mut s = Signed { payload, signature: device.sign(&message).to_vec() };
    let bytes = Zeroizing::new(serde_json::to_vec(&s).map_err(|e| e.to_string())?);
    s.payload.zeroize();
    if bytes.len() > MOST_PACK {
        return Err("the run's workflows are too large to send".into());
    }
    Ok(bytes)
}

// the value, and that `signer` of it signed exactly these bytes
fn read<T: DeserializeOwned>(domain: &[u8], bytes: &[u8], signer: impl Fn(&T) -> [u8; 32]) -> Result<T, String> {
    if bytes.len() > MOST_PACK {
        return Err("too large".into());
    }
    let mut s: Signed = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut message = Zeroizing::new(domain.to_vec());
    message.extend_from_slice(&s.payload);
    let value: Result<T, String> = serde_json::from_slice(&s.payload).map_err(|e| e.to_string());
    s.payload.zeroize();
    let value = value?;
    let sig = Signature::from_slice(&s.signature).map_err(|e| e.to_string())?;
    VerifyingKey::from_bytes(&signer(&value))
        .and_then(|k| k.verify_strict(&message, &sig))
        .map_err(|_| "not signed by the device it names")?;
    Ok(value)
}

impl Pack {
    /// What the run's source is sealed for (`blob::seal`): this run alone
    pub fn source_scope(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::digest(format!("commonty-ci/run-source/v1\0{}", self.warrant.number).as_bytes()).into()
    }

    /// Signed by the warrant's device, for anyone to read: a public run on
    /// another member's box
    pub fn public(&self, device: &dyn Subject) -> Result<Vec<u8>, String> {
        if !self.warrant.public || self.source.is_some() || self.key.is_some() {
            return Err("a pack with a key in it is only ever sealed".into());
        }
        Ok(signed(PACK, self, device)?.to_vec())
    }

    /// Signed, then sealed to one of the owner's own boxes (its CI
    /// transport key)
    pub fn sealed(&self, device: &dyn Subject, to: &[u8; 32]) -> Result<Vec<u8>, String> {
        crypto_box::PublicKey::from_bytes(*to)
            .seal(&mut crypto_box::aead::OsRng, &signed(PACK, self, device)?)
            .map_err(|_| "cannot seal the run's pack".into())
    }

    /// One left in the clear, as the box takes it
    pub fn take_public(bytes: &[u8], here: &Here) -> Result<Pack, String> {
        let p: Pack = read(PACK, bytes, |p: &Pack| p.warrant.signer)?;
        if !p.warrant.public || p.source.is_some() || p.key.is_some() {
            return Err("a private run's pack was not sealed".into());
        }
        p.check(here)
    }

    /// One sealed to this box
    pub fn take_sealed(bytes: &[u8], key: &crypto_box::SecretKey, here: &Here) -> Result<Pack, String> {
        if bytes.len() > MOST_PACK + crypto_box::SEALBYTES {
            return Err("too large".into());
        }
        let plain = Zeroizing::new(key.unseal(bytes).map_err(|_| "the pack is not for this box")?);
        read(PACK, &plain, |p: &Pack| p.warrant.signer)?.check(here)
    }

    fn check(self, here: &Here) -> Result<Pack, String> {
        let w = &self.warrant;
        if !(w.shape_ok() && w.signed() && (here.counts)(&w.signer)) {
            return Err("no current device of the owner's signed this run".into());
        }
        if !w.boxes.contains(here.this_box) {
            return Err("the run is for another box".into());
        }
        if !here.own_box && (!w.public || self.standing || self.source.is_some() || self.key.is_some()) {
            return Err("another member's box runs public code once, with no key of the owner's".into());
        }
        if !w.public && (self.source.is_none() || self.key.is_none()) {
            return Err("a private run without its source or its key".into());
        }
        if here.now >= w.ends || here.now.saturating_add(AHEAD) < w.issued {
            return Err("the run's time is over".into());
        }
        // the very files the warrant names, each once, and no other
        let paths: BTreeSet<&str> = self.flows.iter().map(|f| f.path.as_str()).collect();
        let same = paths.len() == self.flows.len()
            && paths.len() == w.workflows.len()
            && self.flows.iter().all(|f| w.workflows.get(&f.path).is_some_and(|d| *d == digest(&f.file)));
        if !same {
            return Err("the workflows are not the ones the run was started for".into());
        }
        // and what the jobs are told of the commit and the repository is the
        // warrant's too
        let told = |f: &Flow, name: &str| f.context.github[name].as_str().map(str::to_string);
        if !self.flows.iter().all(|f| told(f, "sha").as_ref() == Some(&w.commit) && told(f, "repository").as_ref() == Some(&w.repository)) {
            return Err("the workflows are told of another commit".into());
        }
        if self.source.as_ref().is_some_and(|s| s.digest.len() != 64 || !s.digest.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err("the source has no digest".into());
        }
        if !replaces(here.kept, self.sequence) {
            return Err("a newer pack is here already".into());
        }
        Ok(self)
    }
}

impl Order {
    pub fn sign(mut self, device: &dyn Subject) -> Result<Vec<u8>, String> {
        self.signer = device.public();
        Ok(signed(ORDER, &self, device)?.to_vec())
    }

    /// The order, if this box is to follow it for the run of `warrant`
    pub fn take(bytes: &[u8], warrant: &Warrant, here: &Here) -> Result<Order, String> {
        let o: Order = read(ORDER, bytes, |o: &Order| o.signer)?;
        if !(here.counts)(&o.signer) {
            return Err("no current device of the owner's signed this order".into());
        }
        if o.repository != warrant.repository || o.run != warrant.number {
            return Err("the order is for another run".into());
        }
        if !replaces(here.kept, o.sequence) {
            return Err("a newer order was followed already".into());
        }
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ci_workflow::warrant::Job;
    use ed25519_dalek::SigningKey;

    const FLOW: &str = ".commonty/workflows/ci.yml";
    const FILE: &[u8] = b"on: push\njobs: {a: {runs-on: nixos, steps: [{run: make}]}}\n";

    fn device() -> SigningKey {
        SigningKey::from_bytes(&[1; 32])
    }
    fn hers(k: &[u8; 32]) -> bool {
        *k == device().verifying_key().to_bytes()
    }
    fn box_key() -> crypto_box::SecretKey {
        crypto_box::SecretKey::from([7; 32])
    }
    fn flow() -> Flow {
        let github = serde_json::json!({ "sha": "a".repeat(40), "repository": "ann/tool" });
        Flow { path: FLOW.into(), file: FILE.into(), context: Context { github, ..Default::default() }, stop_on_failure: false }
    }
    fn warrant(public: bool) -> Warrant {
        Warrant {
            repository: "ann/tool".into(),
            public,
            commit: "a".repeat(40),
            number: "0f".repeat(16),
            boxes: ["b".repeat(64)].into(),
            workflows: [(FLOW.to_string(), digest(FILE))].into(),
            jobs: vec![Job { workflow: FLOW.into(), job: "a".into(), secrets: [].into(), writes: [].into() }],
            outsider: false,
            issued: 1_000,
            ends: 2_000,
            signer: [0; 32],
            sig: String::new(),
        }
        .sign(&device())
    }
    fn pack(public: bool) -> Pack {
        Pack {
            warrant: warrant(public),
            sequence: 5,
            standing: false,
            flows: vec![flow()],
            actions: None,
            waits: [].into(),
            source: (!public).then(|| Source { digest: digest(b"bundle"), length: 6, key: [3; 32] }),
            key: (!public).then_some([4; 32]),
        }
    }
    fn here<'a>(this_box: &'a str, counts: &'a dyn Fn(&[u8; 32]) -> bool) -> Here<'a> {
        Here { this_box, own_box: true, now: 1_500, kept: 0, counts }
    }
    fn to_her_box(p: &Pack) -> Vec<u8> {
        p.sealed(&device(), box_key().public_key().as_bytes()).unwrap()
    }

    #[test]
    fn a_private_pack_is_sealed_to_own_boxes() {
        let b = "b".repeat(64);
        let p = pack(false);
        let bytes = to_her_box(&p);
        assert!(Pack::take_sealed(&bytes, &box_key(), &here(&b, &hers)).unwrap() == p);
        // nothing of it can be read without the box's key
        for word in ["ann/tool", FLOW, "runs-on"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word}");
        }
        assert!(Pack::take_sealed(&bytes, &crypto_box::SecretKey::from([8; 32]), &here(&b, &hers)).is_err());
        // never made in the clear, nor taken so, nor by a box that is another's
        assert!(p.public(&device()).is_err());
        let clear = signed(PACK, &p, &device()).unwrap();
        assert!(Pack::take_public(&clear, &here(&b, &hers)).is_err());
        assert!(Pack::take_sealed(&bytes, &box_key(), &Here { own_box: false, ..here(&b, &hers) }).is_err());
        // a public one is for any box, with no key in it
        let open = pack(true).public(&device()).unwrap();
        Pack::take_public(&open, &Here { own_box: false, ..here(&b, &hers) }).unwrap();
        let mut keyed = pack(true);
        keyed.key = Some([4; 32]);
        assert!(keyed.public(&device()).is_err());
        let mut standing = pack(true);
        standing.standing = true;
        assert!(Pack::take_public(&standing.public(&device()).unwrap(), &Here { own_box: false, ..here(&b, &hers) }).is_err());
    }

    #[test]
    fn a_pack_that_is_not_its_warrants_is_refused() {
        let b = "b".repeat(64);
        type Change = (&'static str, &'static dyn Fn(&mut Pack));
        let changes: [Change; 8] = [
            ("another file", &|p| p.flows[0].file.push(b' ')),
            ("a file more", &|p| p.flows.push(Flow { path: "x.yml".into(), ..flow() })),
            ("a file twice", &|p| p.flows.push(flow())),
            ("no file", &|p| p.flows.clear()),
            ("another commit", &|p| p.flows[0].context.github["sha"] = "e".repeat(40).into()),
            ("another repository", &|p| p.flows[0].context.github["repository"] = "ann/other".into()),
            ("no source", &|p| p.source = None),
            ("a changed warrant", &|p| p.warrant.ends += 1),
        ];
        for (what, change) in changes {
            let mut p = pack(false);
            change(&mut p);
            assert!(Pack::take_sealed(&to_her_box(&p), &box_key(), &here(&b, &hers)).is_err(), "{what}");
        }
        let bytes = to_her_box(&pack(false));
        let refused = |h: Here| Pack::take_sealed(&bytes, &box_key(), &h).is_err();
        assert!(refused(here(&"c".repeat(64), &hers)), "another box");
        assert!(refused(here(&b, &|_| false)), "a removed device");
        assert!(refused(Here { now: 2_000, ..here(&b, &hers) }), "over");
        assert!(refused(Here { now: 1_000 - AHEAD - 1, ..here(&b, &hers) }), "long before it was made");
        // the warrant of hers, the rest another's: a box cannot put its own
        // files or keys round a warrant it has
        let mut theirs = pack(false);
        theirs.key = Some([9; 32]);
        let other = SigningKey::from_bytes(&[2; 32]);
        let forged = theirs.sealed(&other, box_key().public_key().as_bytes()).unwrap();
        assert!(Pack::take_sealed(&forged, &box_key(), &here(&b, &hers)).is_err());
    }

    #[test]
    fn an_older_pack_or_order_is_refused() {
        let b = "b".repeat(64);
        let bytes = to_her_box(&pack(false));
        for (kept, taken) in [(0, true), (4, true), (5, false), (6, false)] {
            assert_eq!(Pack::take_sealed(&bytes, &box_key(), &Here { kept, ..here(&b, &hers) }).is_ok(), taken, "{kept}");
        }
        let order = |sequence| Order { repository: "ann/tool".into(), run: "0f".repeat(16), sequence, ask: Ask::Stop, signer: [0; 32] };
        let (w, bytes) = (warrant(false), order(5).sign(&device()).unwrap());
        for (kept, taken) in [(0, true), (4, true), (5, false), (6, false)] {
            assert_eq!(Order::take(&bytes, &w, &Here { kept, ..here(&b, &hers) }).is_ok(), taken, "{kept}");
        }
        assert_eq!(Order::take(&bytes, &w, &here(&b, &hers)).unwrap().ask, Ask::Stop);
        // of another run, by a device that left, by a stranger, or changed
        let again = Warrant { number: "1e".repeat(16), ..warrant(false) };
        assert!(Order::take(&bytes, &again, &here(&b, &hers)).is_err());
        assert!(Order::take(&bytes, &w, &here(&b, &|_| false)).is_err());
        assert!(Order::take(&order(9).sign(&SigningKey::from_bytes(&[2; 32])).unwrap(), &w, &here(&b, &hers)).is_err());
        let mut s: Signed = serde_json::from_slice(&bytes).unwrap();
        s.payload = String::from_utf8(s.payload).unwrap().replace("\"stop\"", "\"runAgain\"").into_bytes();
        assert!(Order::take(&serde_json::to_vec(&s).unwrap(), &w, &here(&b, &hers)).is_err());
        // one is never read as the other
        assert!(Pack::take_public(&bytes, &here(&b, &hers)).is_err());
    }
}

//! The model list (docs/design/ai.md, The model list): one list for devices
//! and boxes, every model file named by SHA-256 and size, signed with a
//! release key and logged like releases, so it can change between releases
//! and never go back.
//!
//! `models.signed` is the list's exact bytes and their SSH signature in one
//! file, so a cache never pairs a new list with an old signature.
//! `models.log` is one line per list, `entry \t base64(signature)`, each
//! naming the line before it by SHA-256, as `releases.log` does. A list is
//! taken only when it is the log's newest line, the log extends the head
//! this device kept, and its counter is higher than the list it holds.
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// The SSH signature namespaces: a release's signature is never a list's
pub const LIST_NAMESPACE: &str = "commonty-model-list";
pub const LOG_NAMESPACE: &str = "commonty-model-log";
/// The file names in the release tagged `index`
pub const SIGNED_FILE: &str = "models.signed";
pub const LOG_FILE: &str = "models.log";
/// Bounds on what is read before anything is checked
pub const MOST_LIST: usize = 2 * 1024 * 1024;
pub const MOST_LOG: usize = 4 * 1024 * 1024;
pub const MOST_MODELS: usize = 512;
const FIRST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    General,
    Coding,
    Vision,
    Small,
    Embedding,
    Speech,
    /// voice activity detection (Dictation's Silero VAD)
    Vad,
}

impl Task {
    pub const ALL: [Task; 7] = [Task::General, Task::Coding, Task::Vision, Task::Small, Task::Embedding, Task::Speech, Task::Vad];

    /// Whether the model runs as a language model, so the fit estimator's
    /// numbers (layers, KV cache, compute buffers) are required
    pub fn is_llm(self) -> bool {
        !matches!(self, Task::Speech | Task::Vad)
    }

    pub fn name(self) -> &'static str {
        match self {
            Task::General => "general",
            Task::Coding => "coding",
            Task::Vision => "vision",
            Task::Small => "small",
            Task::Embedding => "embedding",
            Task::Speech => "speech",
            Task::Vad => "vad",
        }
    }

    pub fn parse(s: &str) -> Option<Task> {
        Task::ALL.into_iter().find(|t| t.name() == s)
    }
}

/// One quantisation of a model: where it is and what it is
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFile {
    /// Q8_0, Q6_K, Q5_K_M, Q4_K_M, Q3_K_M, ...
    pub quant: String,
    /// https://huggingface.co/<owner>/<repo>/resolve/<40-hex commit>/<file>
    pub url: String,
    pub sha256: String,
    pub size: u64,
    /// a vision model's projector, a second file read with this one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projector: Option<Box<ModelFile>>,
}

/// What a request costs in allowance units, per 1,000 tokens (Allowance)
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub prompt: f64,
    pub output: f64,
}

/// A box's probe for this model: the fixed prompt, seed and the expected
/// output's fingerprint (SHA-256 of the text) at temperature 0
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    pub prompt: String,
    pub seed: u64,
    pub tokens: u32,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    pub task: Task,
    pub licence: String,
    /// quality within its task, higher is better (from our evaluation set)
    pub rank: u32,
    /// good enough for the task (Routing: the most private good route wins)
    pub good: bool,
    #[serde(default)]
    pub params_total: u64,
    /// MoE: the parameters one token uses; dense: all of them
    #[serde(default)]
    pub params_active: u64,
    /// MoE: the parameters in the experts (all of them, not one token's)
    #[serde(default)]
    pub params_experts: u64,
    #[serde(default)]
    pub layers: u32,
    /// KV cache bytes per token per full-attention layer, at f16
    #[serde(default)]
    pub kv_bytes_per_token: u64,
    /// sliding-window layers (counted in `layers`) and their window
    #[serde(default)]
    pub sliding_layers: u32,
    #[serde(default)]
    pub window: u32,
    #[serde(default)]
    pub context_max: u32,
    /// llama.cpp's compute buffers at a 512-token batch, measured when the
    /// list was made
    #[serde(default)]
    pub compute_bytes: u64,
    pub cost: Cost,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<Probe>,
    /// best first: Q8_0 down
    pub files: Vec<ModelFile>,
}

impl Model {
    pub fn is_moe(&self) -> bool {
        self.params_experts > 0 && self.params_active < self.params_total
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelList {
    pub counter: u64,
    pub created: u64,
    pub models: Vec<Model>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooLarge,
    Format(String),
    NotSigned,
    Log(String),
    NotInLog,
    Rewritten(u64),
    Shorter(u64),
    Old { held: u64, offered: u64 },
    Unchanged,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooLarge => write!(f, "the model list is larger than any list is"),
            Error::Format(e) => write!(f, "the model list is not written as lists are: {e}"),
            Error::NotSigned => write!(f, "the model list is not signed by a release key"),
            Error::Log(e) => write!(f, "the model log does not check: {e}"),
            Error::NotInLog => write!(f, "the model list is not the model log's newest line"),
            Error::Rewritten(n) => write!(f, "the model log was rewritten at line {n}: refused"),
            Error::Shorter(n) => write!(f, "the model log is shorter than the one seen before (line {n}): refused"),
            Error::Old { held, offered } => write!(f, "model list {offered} is not newer than the one held ({held})"),
            Error::Unchanged => write!(f, "the model list has not changed"),
        }
    }
}

impl std::error::Error for Error {}

fn bad(e: impl fmt::Display) -> Error {
    Error::Format(e.to_string())
}

/// A file's address: Hugging Face at a fixed commit, nothing else
pub fn url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://huggingface.co/") else { return false };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 5 || parts[2] != "resolve" || !crate::is_hex(parts[3], 40) {
        return false;
    }
    let name_ok = |p: &str| {
        !p.is_empty() && p != "." && p != ".." && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    parts[..2].iter().all(|p| name_ok(p)) && parts[4..].iter().all(|p| name_ok(p))
}

fn file_ok(f: &ModelFile) -> Result<(), Error> {
    if !url_ok(&f.url) {
        return Err(bad(format!("{} is not a file at a fixed commit", f.url)));
    }
    if !crate::is_hex(&f.sha256, 64) || f.size == 0 || f.size > 1 << 40 {
        return Err(bad(format!("{}: hash or size", f.url)));
    }
    if f.quant.is_empty() || f.quant.len() > 16 || !f.quant.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(bad("a quant's name"));
    }
    if let Some(p) = &f.projector {
        if p.projector.is_some() {
            return Err(bad("a projector of a projector"));
        }
        file_ok(p)?;
    }
    Ok(())
}

impl ModelList {
    /// The list's bytes, checked: every field in bounds, every file at a
    /// fixed address with a hash, ids unique
    pub fn parse(bytes: &[u8]) -> Result<ModelList, Error> {
        if bytes.len() > MOST_LIST {
            return Err(Error::TooLarge);
        }
        let list: ModelList = serde_json::from_slice(bytes).map_err(bad)?;
        list.check()?;
        Ok(list)
    }

    pub fn check(&self) -> Result<(), Error> {
        if self.models.len() > MOST_MODELS {
            return Err(Error::TooLarge);
        }
        let mut ids = BTreeSet::new();
        for m in &self.models {
            let id_ok = !m.id.is_empty() && m.id.len() <= 64 && m.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._".contains(&b));
            if !id_ok || !ids.insert(m.id.as_str()) {
                return Err(bad(format!("model id {:?}", m.id)));
            }
            if m.name.is_empty() || m.name.len() > 80 || m.licence.is_empty() || m.licence.len() > 40 {
                return Err(bad(format!("{}: name or licence", m.id)));
            }
            if m.files.is_empty() || m.files.len() > 16 {
                return Err(bad(format!("{}: no files", m.id)));
            }
            if m.task.is_llm() && (m.layers == 0 || m.context_max == 0 || m.kv_bytes_per_token == 0 || m.compute_bytes == 0) {
                return Err(bad(format!("{}: no layers, context or memory figures", m.id)));
            }
            if (m.task.is_llm() && m.params_active == 0) || m.params_active > m.params_total || m.params_experts > m.params_total {
                return Err(bad(format!("{}: parameters", m.id)));
            }
            if m.sliding_layers > m.layers || (m.sliding_layers > 0 && m.window == 0) {
                return Err(bad(format!("{}: sliding window", m.id)));
            }
            let finite = |x: f64| x.is_finite() && (0.0..1e6).contains(&x);
            if !finite(m.cost.prompt) || !finite(m.cost.output) {
                return Err(bad(format!("{}: cost", m.id)));
            }
            if let Some(p) = &m.probe {
                if p.prompt.len() > 4096 || !crate::is_hex(&p.fingerprint, 64) || p.tokens == 0 || p.tokens > 512 {
                    return Err(bad(format!("{}: probe", m.id)));
                }
            }
            for f in &m.files {
                file_ok(f)?;
            }
        }
        Ok(())
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    /// A task's models, best first
    pub fn for_task(&self, task: Task) -> Vec<&Model> {
        let mut out: Vec<&Model> = self.models.iter().filter(|m| m.task == task).collect();
        out.sort_by(|a, b| b.rank.cmp(&a.rank).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// The file with this hash, and its model
    pub fn file(&self, sha256: &str) -> Option<(&Model, &ModelFile)> {
        self.models.iter().find_map(|m| {
            m.files.iter().find_map(|f| {
                if f.sha256 == sha256 {
                    Some((m, f))
                } else {
                    f.projector.as_deref().filter(|p| p.sha256 == sha256).map(|p| (m, p))
                }
            })
        })
    }
}

/// `models.signed`: the list's exact bytes and the SSH signature over them
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signed {
    pub list: String,
    pub signature: String,
}

/// One line of `models.log`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub seq: u64,
    pub prev: String,
    pub counter: u64,
    /// SHA-256 of the list's bytes
    pub list: String,
    pub created: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub entry: Entry,
    pub signature: String,
    pub text: String,
}

impl Line {
    pub fn hash(&self) -> String {
        crate::sha256_hex(self.text.as_bytes())
    }
}

/// What a device or box keeps of the last list it took
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// the log's line it saw last
    pub seq: Option<u64>,
    pub hash: Option<String>,
    /// the list it holds (a release's built-in list counts)
    pub counter: u64,
}

/// A signature by one of `keys` (OpenSSH public key lines) in `namespace`
pub fn signed_by(keys: &[String], namespace: &str, message: &[u8], armour: &str) -> bool {
    let Ok(sig) = ssh_key::SshSig::from_pem(armour.trim()) else { return false };
    keys.iter().take(32).any(|line| {
        ssh_key::PublicKey::from_openssh(line).is_ok_and(|k| k.verify(namespace, message, &sig).is_ok())
    })
}

/// Every line, its order, chain, counters and signature
pub fn parse_log(text: &str, keys: &[String]) -> Result<Vec<Line>, Error> {
    if text.len() > MOST_LOG {
        return Err(Error::TooLarge);
    }
    let mut out: Vec<Line> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let log = |e: &str| Error::Log(format!("line {i}: {e}"));
        let (json, sig) = raw.split_once('\t').ok_or_else(|| log("no signature"))?;
        let entry: Entry = serde_json::from_str(json).map_err(|e| log(&e.to_string()))?;
        if serde_json::to_string(&entry).ok().as_deref() != Some(json) {
            return Err(log("not written as entries are"));
        }
        if entry.seq != i as u64 {
            return Err(log("out of order"));
        }
        let prev = out.last().map_or(FIRST.to_string(), Line::hash);
        if entry.prev != prev {
            return Err(log("does not follow the line before it"));
        }
        if out.last().is_some_and(|l| entry.counter <= l.entry.counter) {
            return Err(log("goes back"));
        }
        if !crate::is_hex(&entry.list, 64) {
            return Err(log("not a digest"));
        }
        let armour = B64.decode(sig).ok().and_then(|b| String::from_utf8(b).ok()).ok_or_else(|| log("signature"))?;
        if !signed_by(keys, LOG_NAMESPACE, json.as_bytes(), &armour) {
            return Err(log("not signed by a release key"));
        }
        out.push(Line { entry, signature: armour, text: raw.to_string() });
    }
    Ok(out)
}

/// The offered list taken, or why not. `keys` are the release keys that
/// may sign on their own (people's, not CI's, which signs only with build
/// provenance). On success the new `Kept` is returned to be saved; on any
/// error the caller keeps what it had
pub fn accept(kept: &Kept, signed: &[u8], log: &str, keys: &[String]) -> Result<(ModelList, Kept), Error> {
    if signed.len() > MOST_LIST + 64 * 1024 {
        return Err(Error::TooLarge);
    }
    let s: Signed = serde_json::from_slice(signed).map_err(bad)?;
    if !signed_by(keys, LIST_NAMESPACE, s.list.as_bytes(), &s.signature) {
        return Err(Error::NotSigned);
    }
    let list = ModelList::parse(s.list.as_bytes())?;
    let lines = parse_log(log, keys)?;
    if let (Some(seq), Some(hash)) = (kept.seq, kept.hash.as_ref()) {
        let line = lines.get(seq as usize).ok_or(Error::Shorter(seq))?;
        if &line.hash() != hash {
            return Err(Error::Rewritten(seq));
        }
    }
    let last = lines.last().ok_or(Error::NotInLog)?;
    if last.entry.list != crate::sha256_hex(s.list.as_bytes()) || last.entry.counter != list.counter {
        return Err(Error::NotInLog);
    }
    if list.counter == kept.counter && kept.hash.as_deref() == Some(&last.hash()) {
        return Err(Error::Unchanged);
    }
    if list.counter <= kept.counter {
        return Err(Error::Old { held: kept.counter, offered: list.counter });
    }
    let next = Kept { seq: Some(last.entry.seq), hash: Some(last.hash()), counter: list.counter };
    Ok((list, next))
}

/// The log line for a new list: the entry's exact text, which the signer
/// signs in `LOG_NAMESPACE` and appends as `text \t base64(armour)`
pub fn next_entry(lines: &[Line], list: &[u8], counter: u64, created: u64) -> Result<String, Error> {
    if lines.last().is_some_and(|l| counter <= l.entry.counter) {
        return Err(Error::Old { held: lines.last().map_or(0, |l| l.entry.counter), offered: counter });
    }
    let entry = Entry {
        seq: lines.len() as u64,
        prev: lines.last().map_or(FIRST.to_string(), Line::hash),
        counter,
        list: crate::sha256_hex(list),
        created,
    };
    serde_json::to_string(&entry).map_err(bad)
}

pub fn log_line(entry: &str, armour: &str) -> String {
    format!("{entry}\t{}\n", B64.encode(armour.as_bytes()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ssh_key::{private::Ed25519Keypair, HashAlg, LineEnding, PrivateKey};

    pub fn key(seed: u8) -> PrivateKey {
        PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
    }

    pub fn public(k: &PrivateKey) -> String {
        k.public_key().to_openssh().unwrap()
    }

    fn sign(k: &PrivateKey, ns: &str, msg: &[u8]) -> String {
        k.sign(ns, HashAlg::Sha512, msg).unwrap().to_pem(LineEnding::LF).unwrap()
    }

    pub fn sample_model(id: &str, task: Task, rank: u32) -> Model {
        Model {
            id: id.into(),
            name: id.into(),
            task,
            licence: "Apache-2.0".into(),
            rank,
            good: rank >= 50,
            params_total: 4_000_000_000,
            params_active: 4_000_000_000,
            params_experts: 0,
            layers: 36,
            kv_bytes_per_token: 4096,
            sliding_layers: 0,
            window: 0,
            context_max: 32768,
            compute_bytes: 300 << 20,
            cost: Cost { prompt: 0.1, output: 1.0 },
            probe: None,
            files: vec![ModelFile {
                quant: "Q4_K_M".into(),
                url: format!("https://huggingface.co/org/{id}/resolve/{}/{id}-Q4_K_M.gguf", "a".repeat(40)),
                sha256: crate::sha256_hex(id.as_bytes()),
                size: 2_500_000_000,
                projector: None,
            }],
        }
    }

    fn list(counter: u64) -> Vec<u8> {
        serde_json::to_vec(&ModelList { counter, created: 1, models: vec![sample_model("m1", Task::General, 80)] }).unwrap()
    }

    struct Fleet {
        k: PrivateKey,
        log: String,
    }

    impl Fleet {
        fn publish(&mut self, counter: u64) -> Vec<u8> {
            let bytes = list(counter);
            let lines = parse_log(&self.log, &[public(&self.k)]).unwrap();
            let entry = next_entry(&lines, &bytes, counter, 9).unwrap();
            self.log.push_str(&log_line(&entry, &sign(&self.k, LOG_NAMESPACE, entry.as_bytes())));
            let text = String::from_utf8(bytes).unwrap();
            serde_json::to_vec(&Signed { signature: sign(&self.k, LIST_NAMESPACE, text.as_bytes()), list: text }).unwrap()
        }
    }

    #[test]
    fn speech_and_vad_entries_need_no_language_model_figures() {
        let vad = r#"{"counter":1,"created":1,"models":[{"id":"silero-vad-6.2","name":"Silero VAD","task":"vad","licence":"MIT",
            "rank":1,"good":true,"cost":{"prompt":0,"output":0},
            "files":[{"quant":"F32","url":"https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin",
            "sha256":"2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987","size":885098}]}]}"#;
        let l = ModelList::parse(vad.as_bytes()).unwrap();
        assert_eq!(l.for_task(Task::Vad).len(), 1);
        // the same entry as a language model is refused: zeros are not figures
        assert!(ModelList::parse(vad.replace("\"vad\"", "\"general\"").as_bytes()).is_err());
        let mut m = sample_model("asr", Task::Speech, 60);
        m.layers = 0;
        m.kv_bytes_per_token = 0;
        m.compute_bytes = 0;
        m.context_max = 0;
        let list = ModelList { counter: 1, created: 1, models: vec![m] };
        assert!(list.check().is_ok());
    }

    #[test]
    fn a_signed_logged_newer_list_is_taken_and_moves_the_head() {
        let mut f = Fleet { k: key(1), log: String::new() };
        let keys = vec![public(&f.k)];
        let s1 = f.publish(1);
        let (l1, k1) = accept(&Kept::default(), &s1, &f.log, &keys).unwrap();
        assert_eq!(l1.counter, 1);
        assert_eq!(k1.seq, Some(0));
        let s2 = f.publish(2);
        let (_, k2) = accept(&k1, &s2, &f.log, &keys).unwrap();
        assert_eq!((k2.seq, k2.counter), (Some(1), 2));
        assert_eq!(accept(&k2, &s2, &f.log, &keys).unwrap_err(), Error::Unchanged);
    }

    #[test]
    fn a_stranger_signed_list_is_refused() {
        let mut f = Fleet { k: key(1), log: String::new() };
        let s = f.publish(1);
        assert_eq!(accept(&Kept::default(), &s, &f.log, &[public(&key(2))]).unwrap_err(), Error::NotSigned);
    }

    #[test]
    fn a_list_not_the_newest_in_the_log_is_refused() {
        let mut f = Fleet { k: key(1), log: String::new() };
        let keys = vec![public(&f.k)];
        let s1 = f.publish(1);
        let _s2 = f.publish(2);
        // the older list, with the newer log: not its newest line
        assert_eq!(accept(&Kept::default(), &s1, &f.log, &keys).unwrap_err(), Error::NotInLog);
        // and a signed list the log never had
        let mut g = Fleet { k: key(1), log: String::new() };
        let lone = g.publish(7);
        assert_eq!(accept(&Kept::default(), &lone, &f.log, &keys).unwrap_err(), Error::NotInLog);
    }

    #[test]
    fn a_log_cut_short_rewritten_or_forked_is_refused() {
        let mut f = Fleet { k: key(1), log: String::new() };
        let keys = vec![public(&f.k)];
        f.publish(1);
        let s2 = f.publish(2);
        let (_, kept) = accept(&Kept::default(), &s2, &f.log, &keys).unwrap();
        // cut short to the first line, with its list
        let mut short = Fleet { k: key(1), log: String::new() };
        let s1 = short.publish(1);
        assert_eq!(accept(&kept, &s1, &short.log, &keys).unwrap_err(), Error::Shorter(1));
        // a fork: the same key signs another history for this device
        let mut fork = Fleet { k: key(1), log: String::new() };
        fork.publish(1);
        let mut other = fork.log.clone();
        let lines = parse_log(&other, &keys).unwrap();
        let bytes = serde_json::to_vec(&ModelList { counter: 5, created: 2, models: vec![] }).unwrap();
        let entry = next_entry(&lines, &bytes, 5, 3).unwrap();
        other.push_str(&log_line(&entry, &sign(&f.k, LOG_NAMESPACE, entry.as_bytes())));
        let text = String::from_utf8(bytes).unwrap();
        let s5 = serde_json::to_vec(&Signed { signature: sign(&f.k, LIST_NAMESPACE, text.as_bytes()), list: text }).unwrap();
        assert_eq!(accept(&kept, &s5, &other, &keys).unwrap_err(), Error::Rewritten(1));
        // a line changed in place breaks its signature or the chain
        let tampered = f.log.replacen("\"created\":9", "\"created\":8", 1);
        assert!(matches!(accept(&Kept::default(), &s2, &tampered, &keys).unwrap_err(), Error::Log(_)));
    }

    #[test]
    fn an_older_list_than_the_one_held_is_refused() {
        let mut f = Fleet { k: key(1), log: String::new() };
        let keys = vec![public(&f.k)];
        let s = f.publish(3);
        // a release built with list 4 holds 4: list 3 from the index is old
        let built_in = Kept { seq: None, hash: None, counter: 4 };
        assert_eq!(accept(&built_in, &s, &f.log, &keys).unwrap_err(), Error::Old { held: 4, offered: 3 });
    }

    #[test]
    fn the_list_checks_its_files() {
        let mut m = sample_model("m", Task::General, 1);
        let ok = ModelList { counter: 1, created: 1, models: vec![m.clone()] };
        ok.check().unwrap();
        for url in [
            "http://huggingface.co/o/r/resolve/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/f.gguf",
            "https://huggingface.co/o/r/resolve/main/f.gguf",
            "https://huggingface.co/o/r/resolve/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/../f.gguf",
            "https://evil.example/o/r/resolve/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/f.gguf",
        ] {
            m.files[0].url = url.into();
            let l = ModelList { counter: 1, created: 1, models: vec![m.clone()] };
            assert!(l.check().is_err(), "{url}");
        }
        let mut dup = ok.clone();
        dup.models.push(ok.models[0].clone());
        assert!(dup.check().is_err());
    }
}

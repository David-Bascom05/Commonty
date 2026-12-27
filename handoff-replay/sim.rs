//! Measuring only: the real parts on a clock with the phone's computing times
use crate::commit::Committer;
use crate::engine::Translator;
use crate::listen::{Follower, Phrase, Recogniser};
use crate::native::{Listener, Native};
use crate::text;
use crate::voice::{Out, Queue};
use crate::Lang;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

pub const HEAR: f64 = 0.113; // one 480 ms piece on the phone
pub const BATCH: f64 = 0.18;
pub const TOKEN: f64 = 0.065;

struct Timed(Listener);
impl Recogniser for Timed {
    fn hear(&mut self, p: &[i16]) -> Result<String, crate::Error> { self.0.hear(p) }
    fn finish(&mut self) -> Result<String, crate::Error> { self.0.finish() }
}

/// phrases with the time each was written; `fed`: samples heard till then
pub fn listen(models: &Path, sound: &[i16]) -> Vec<(f64, Phrase)> {
    let mut f = Follower::new(Box::new(Timed(Listener::open(models).unwrap())));
    let (mut out, mut free) = (Vec::new(), 0.0f64);
    let n = sound.len().div_ceil(1280);
    for (i, part) in sound.chunks(1280).enumerate() {
        let avail = ((i + 1) * 1280) as f64 / 16000.0;
        let from = Instant::now();
        let mut p = part.to_vec();
        let phrase = f.hear(&mut p, i + 1 == n).unwrap();
        let ran = from.elapsed() > Duration::from_millis(12);
        free = free.max(avail) + if ran { HEAR } else { 0.002 };
        if let Some(p) = phrase { out.push((free, p)); }
    }
    out
}

pub type Memo = HashMap<String, (Vec<String>, String, Vec<(usize, f32)>)>;

/// The judge: which of the words not yet final are taken at once. For the word
/// `i` places after the final ones: its own least probability, the product of
/// all from the final ones up to it, and how many words stand after it
pub fn feats(units: &[String], have: usize, sure: &[(usize, f32)], start: usize) -> Vec<(f64, f64, usize)> {
    let (mut at, mut cum, mut k) = (start, 1.0f64, 0);
    let mut out = Vec::new();
    for (i, u) in units.iter().enumerate().skip(have) {
        at += u.len();
        let mut least = 1.0f64;
        while k < sure.len() && (k == 0 || sure[k - 1].0 < at) {
            least = least.min(sure[k].1.into());
            cum *= f64::from(sure[k].1);
            k += 1;
        }
        out.push((least, cum, units.len() - 1 - i));
    }
    out
}

pub fn judged(f: &(f64, f64, usize), i: usize) -> bool {
    use std::sync::OnceLock;
    static W: OnceLock<Vec<f64>> = OnceLock::new();
    // least probability, product, words after it, most words taken at once
    let w = W.get_or_init(|| std::env::var("JUDGE").unwrap_or_default().split(',').filter_map(|x| x.parse().ok()).collect());
    if w.is_empty() { return false; }
    // logistic over log-odds of both, and the distance
    let lo = |p: f64| (p.clamp(1e-4, 1.0 - 1e-4) / (1.0 - p.clamp(1e-4, 1.0 - 1e-4))).ln();
    w[0] + w[1] * lo(f.0) + w[2] * lo(f.1) + w[3] * (f.2.min(6) as f64) + w[4] * (i.min(6) as f64) > 0.0
}

/// what became final and when: (time, line, whole final text, line over)
pub struct Final { pub at: f64, pub line: u64, pub solid: String, pub over: bool, pub heard: String }

pub fn translate(phrases: &[(f64, Phrase)], to: Lang, native: &mut dyn FnMut() -> Native, model: &mut Option<Native>, memo: &mut Memo) -> Vec<Final> {
    let from = if to == Lang::En { Lang::Zh } else { Lang::En };
    let quiet = std::env::var("QUIET").is_ok();
    let mut out = Vec::new();
    let (mut now, mut i) = (0.0f64, 0);
    let mut c = Committer::default();
    let mut before_text = String::new();
    while i < phrases.len() {
        now = now.max(phrases[i].0);
        // only the newest words of a line are worth translating
        while i + 1 < phrases.len() && phrases[i + 1].0 <= now && phrases[i + 1].1.line == phrases[i].1.line { i += 1; }
        let p = &phrases[i].1;
        let have = c.committed();
        let key = format!("{to:?}|{}|{}|{}|{}", p.text, have, p.last, before_text);
        if !memo.contains_key(&key) {
            let m = model.get_or_insert_with(&mut *native);
            let mut told = Vec::new();
            // the draft the library keeps is the last text: a repeat puts it there
            let made = m.translate(from, to, &p.text, &have, p.last, &mut |t| told.push(t.to_string())).unwrap();
            let sure = m.sure();
            memo.insert(key.clone(), (told, made, sure));
        }
        let (told, made, sure) = memo[&key].clone();
        let units = text::units(&made);
        let n_have = text::units(&have).len();
        let start = made.len() - units.iter().skip(n_have).map(String::len).sum::<usize>();
        let fs = feats(&units, n_have, &sure, start);
        LOG.with(|l| l.borrow_mut().push(serde_json::json!([now, p.line, p.last, p.text, n_have, units, fs])));
        let early = |c: &mut Committer, t: &str| {
            if p.last { return; }
            // the last word of what is told may still grow
            let whole = text::units(t).len().saturating_sub(1);
            let mut upto = c.committed_len();
            while upto < whole && upto >= n_have && judged(&fs[upto - n_have], upto - n_have) { upto += 1; }
            c.force(&units, upto);
        };
        let mut at = now + BATCH;
        let mut had = have.len();
        for t in &told {
            c.begin(t, p.last);
            early(&mut c, t);
            if c.committed().len() > had {
                had = c.committed().len();
                out.push(Final { at, line: p.line, solid: c.committed(), over: false, heard: p.text.clone() });
            }
            if p.last { at += TOKEN; }
        }
        c.offer(&made, p.last);
        early(&mut c, &made);
        if !p.last { at += 2.0 * TOKEN; }
        out.push(Final { at, line: p.line, solid: c.committed(), over: p.last, heard: p.text.clone() });
        before_text = if p.last { String::new() } else { made };
        if p.last { c = Committer::default(); }
        now = at;
        // the listener's next piece of sound brought no word: what stands is final,
        // though the line may go on
        let next = phrases[i].0 + 0.48 + 0.02;
        if quiet && !p.last && phrases.get(i + 1).is_some_and(|n| n.0 > next.max(now)) {
            now = now.max(next);
            let have = c.committed();
            let key = format!("{to:?}|{}|{}|quiet|{}", p.text, have, before_text);
            if !memo.contains_key(&key) {
                let m = model.get_or_insert_with(&mut *native);
                let mut told = Vec::new();
                let made = m.translate(from, to, &p.text, &have, true, &mut |t| told.push(t.to_string())).unwrap();
                memo.insert(key.clone(), (told, made, Vec::new()));
            }
            let (told, made, _) = memo[&key].clone();
            // a mark the speaker did not make is not said to be there
            let made = if text::ends_clause(&p.text) { made } else { made.trim_end_matches(['.', ',', '!', '?', '。', '，', '！', '？', '…']).to_string() };
            let mut at = now + BATCH;
            for t in told.iter().filter(|t| made.starts_with(t.as_str())) {
                c.begin(t, true);
                out.push(Final { at, line: p.line, solid: c.committed(), over: false, heard: p.text.clone() });
                at += TOKEN;
            }
            c.offer(&made, true);
            out.push(Final { at, line: p.line, solid: c.committed(), over: false, heard: p.text.clone() });
            before_text = String::new();
            now = at;
        }
        i += 1;
    }
    out
}

/// for each piece said: start, seconds, speed, text, and the lines its units come from
pub fn speak(finals: &[Final], to: Lang) -> Vec<(u64, usize, f64)> {
    let zero = Instant::now();
    let at = |s: f64| zero + Duration::from_secs_f64(s);
    let unit = if to == Lang::En { 0.43 } else { 0.24 };
    let mut q = Queue::default();
    let mut out: Vec<(u64, usize, f64)> = Vec::new();
    let mut waiting: Vec<(u64, usize, String)> = Vec::new();
    let mut count: HashMap<u64, usize> = HashMap::new();
    let (mut i, mut now, mut busy, mut done) = (0, 0.0f64, 0.0f64, None::<(u64, f64)>);
    loop {
        let next_final = finals.get(i).map(|f| f.at);
        let t = match (next_final, done) {
            (Some(f), Some((_, d))) => f.min(d),
            (Some(f), None) => f,
            (None, Some((_, d))) => d,
            (None, None) => break,
        };
        now = now.max(t);
        if done.is_some_and(|(_, d)| d <= now) { q.done(done.take().unwrap().0); }
        while let Some(f) = finals.get(i).filter(|f| f.at <= now) {
            if let Some(p) = q.piece(f.line, &f.solid) {
                for u in text::units(&p) {
                    let n = count.entry(f.line).or_default();
                    waiting.push((f.line, *n, text::key(&u)));
                    *n += 1;
                }
                q.add(Out::Earbuds, p, to, at(f.at), 0);
            }
            i += 1;
        }
        for u in q.ready(at(now)) {
            let speed = f64::from(u.speed) / 100.0;
            let words = text::units(&u.text);
            let start = busy.max(now + 0.08);
            let mut t = start;
            let mut w = 0;
            for word in &words {
                t += unit / speed;
                let k = text::key(word);
                // units left unsaid are passed over
                let Some(skip) = waiting[w..].iter().take(12).position(|x| x.2 == k) else { continue };
                out.push((waiting[w + skip].0, waiting[w + skip].1, t));
                w += skip + 1;
            }
            // what was joined into this piece is all that waited
            let all = if i >= finals.len() || true { waiting.len() } else { w };
            waiting.drain(..all);
            busy = t;
            done = Some((u.id, (t - 0.15).max(now + 0.01)));
        }
    }
    out
}

pub fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (models, folder, to) = (Path::new(&a[1]), Path::new(&a[2]), if a[3] == "zh" { Lang::Zh } else { Lang::En });
    let memo_path = folder.join(std::env::var("MEMO").unwrap_or("memo2.json".into()));
    let mut memo: Memo = std::fs::read(&memo_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut model = None;
    let mut open = || Native::open(&models.join("translate.gguf"), None).unwrap();
    let mut result = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "raw")).collect();
    names.sort();
    for p in names {
        let raw = std::fs::read(&p).unwrap();
        let sound: Vec<i16> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let from = Instant::now();
        let cache = p.with_extension("phrases");
        let phrases: Vec<(f64, Phrase)> = match std::fs::read(&cache) {
            Ok(b) => serde_json::from_slice::<Vec<(f64, u64, String, bool)>>(&b).unwrap().into_iter().map(|(t, line, text, last)| (t, Phrase { line, lang: text::detect(&text), text, last })).collect(),
            Err(_) => listen(models, &sound),
        };        let t1 = from.elapsed();
        let finals = translate(&phrases, to, &mut open, &mut model, &mut memo);
        eprintln!("{}: {} s of sound, heard in {:?}, translated in {:?}, {} phrases", p.display(), sound.len() / 16000, t1, from.elapsed() - t1, phrases.len());
        std::fs::write(&memo_path, serde_json::to_vec(&memo).unwrap()).unwrap();
        let spoken = speak(&finals, to);
        result.push(serde_json::json!({
            "name": p.file_stem().unwrap().to_str().unwrap(),
            "phrases": phrases.iter().map(|(t, p)| serde_json::json!([t, p.line, p.text, p.last])).collect::<Vec<_>>(),
            "finals": finals.iter().map(|f| serde_json::json!([f.at, f.line, f.solid, f.over, f.heard])).collect::<Vec<_>>(),
            "spoken": spoken,
            "steps": LOG.with(|l| l.take()),
        }));
    }
    std::fs::write(&a[4], serde_json::to_vec(&result).unwrap()).unwrap();
}

thread_local! { static LOG: std::cell::RefCell<Vec<serde_json::Value>> = const { std::cell::RefCell::new(Vec::new()) }; }

/// Measuring: the same translator's work on each whole line, into ref.json
pub fn refs() {
    let a: Vec<String> = std::env::args().collect();
    let (models, folder, to) = (Path::new(&a[1]), Path::new(&a[2]), if a[3] == "zh" { Lang::Zh } else { Lang::En });
    let from = if to == Lang::En { Lang::Zh } else { Lang::En };
    let mut m = Native::open(&models.join("translate.gguf"), None).unwrap();
    let mut out: HashMap<String, String> = HashMap::new();
    for p in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "phrases")) {
        for (_, _, text, last) in serde_json::from_slice::<Vec<(f64, u64, String, bool)>>(&std::fs::read(&p).unwrap()).unwrap() {
            if last { let t = m.translate(from, to, &text, "", true, &mut |_| {}).unwrap(); out.insert(text, t); }
        }
    }
    std::fs::write(folder.join("ref.json"), serde_json::to_vec(&out).unwrap()).unwrap();
}

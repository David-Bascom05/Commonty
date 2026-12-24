//! The translator's benchmark (docs/design/translator.md, Benchmark): runs
//! a pipeline over the EN<->ZH test set on a clock and prints latency, lag,
//! real-time factor and quality. The same program runs on a Linux computer
//! and, built for aarch64, in `adb shell` on the phone.

use commonty_translate::engines::checked::{Checked, Pace};
use commonty_translate::engines::{llama, process::Process, Heard, Recogniser, Speaker, Translation, Translator};
use commonty_translate::policy::Policy;
use commonty_translate::session::{Ears, Follower, Listen, Phrase, Session, Settings};
use commonty_translate::sim::{self, Assumed, Run};
use commonty_translate::{audio, live, metrics, text, Lang};
use serde::Deserialize;
use serde_json::json;
use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

const HELP: &str = "translate-bench --data <pairs.jsonl> --mt <engine> [--asr <engine>|--asr oracle]
  [--tts <engine>] [--policy agree|sure|hold:N|wait:N|offline] [--chunk-ms 500] [--source-hold 1] [--steady] [--settle-ms 200] [--pause-ms 600] [--most-ms 10000]
  [--limit N] [--out report.json] [--free]
  [--live SECONDS [--gap-ms 800] [--stream] [--check <engine> [--check-every 2500] [--check-ahead 600] [--check-wait 1500]] [--log FILE [--state FILE]]]: in real time, listening and translating at once; 0 for once through
--log: every step is one line in FILE, on the disk before the next, with the last line of --state beside it; a FILE that is there already is gone on with where it stops
an engine is http://127.0.0.1:PORT (llama-server) or cmd:PROGRAM ARGS
--asr oracle: the reference's words at an even rate, to time translation alone";

#[derive(Deserialize)]
struct Item {
    id: String,
    from: Lang,
    to: Lang,
    audio: PathBuf,
    source: String,
    reference: String,
}

/// The samples of a 16 kHz mono 16-bit WAV
fn samples(data: &[u8]) -> Result<Vec<i16>, String> {
    let mut at = 12;
    while let Some(head) = data.get(at..at + 8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = data.get(at + 8..(at + 8).saturating_add(size).min(data.len())).unwrap_or_default();
        match &head[..4] {
            b"fmt " if body.get(..8) != Some(&[1, 0, 1, 0, 0x80, 0x3e, 0, 0]) => return Err("not 16 kHz mono PCM".into()),
            b"data" => return Ok(body.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()),
            _ => {}
        }
        at = at.saturating_add(8 + size + (size & 1));
    }
    Err("no samples".into())
}

/// Knows the words: reveals them at an even rate over the speech
struct Oracle {
    units: Vec<String>,
    speech: usize,
    threshold: f32,
    segment: u64,
    /// words of earlier segments, and of this one so far
    before: usize,
    shown: usize,
}

impl Oracle {
    fn new(source: &str, pcm: &[i16]) -> Oracle {
        let threshold = audio::Noise::of(pcm);
        let speech = audio::speech_end(pcm, threshold).unwrap_or(0) - audio::speech_start(pcm, threshold).unwrap_or(0);
        Oracle { units: text::units(source), speech, threshold, segment: 0, before: 0, shown: 0 }
    }
}

impl Recogniser for Oracle {
    fn recognise(&mut self, segment: u64, pcm: &[i16], _: bool) -> Result<Heard, String> {
        if segment != self.segment {
            (self.segment, self.before, self.shown) = (segment, self.before + self.shown, 0);
        }
        let start = audio::speech_start(pcm, self.threshold).unwrap_or(0);
        let end = audio::speech_end(pcm, self.threshold).unwrap_or(0);
        let left = &self.units[self.before..];
        self.shown = (self.units.len() * (end - start)).div_ceil(self.speech.max(1)).min(left.len());
        Ok(Heard { text: left[..self.shown].concat().trim_start().to_string(), ..Heard::default() })
    }
}

enum Asr {
    Oracle(Oracle),
    Server(llama::Asr),
    Program(Process),
}

impl Recogniser for Asr {
    fn recognise(&mut self, segment: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
        match self {
            Asr::Oracle(e) => e.recognise(segment, pcm, last),
            Asr::Server(e) => e.recognise(segment, pcm, last),
            Asr::Program(e) => e.recognise(segment, pcm, last),
        }
    }
}

fn translator(engine: &str) -> Result<Box<dyn Translator>, String> {
    Ok(match engine.strip_prefix("cmd:") {
        Some(command) => Box::new(Process::start(command)?),
        None => Box::new(llama::Mt::new(engine)?),
    })
}

/// An engine and the time and calls it has taken
struct Timed<E>(E, Rc<Cell<(f64, u32)>>);

impl<E> Timed<E> {
    fn time<T>(&mut self, f: impl FnOnce(&mut E) -> T) -> T {
        let started = Instant::now();
        let out = f(&mut self.0);
        let (ms, calls) = self.1.get();
        self.1.set((ms + started.elapsed().as_secs_f64() * 1000.0, calls + 1));
        out
    }
}

impl<E: Recogniser> Recogniser for Timed<E> {
    fn recognise(&mut self, segment: u64, pcm: &[i16], last: bool) -> Result<Heard, String> {
        self.time(|e| e.recognise(segment, pcm, last))
    }
}

struct Either(Box<dyn Listen>);

impl Listen for Either {
    fn push(&mut self, pcm: &[i16]) {
        self.0.push(pcm);
    }

    fn hear(&mut self, end: bool) -> Result<Option<Phrase>, String> {
        self.0.hear(end)
    }
}

struct Borrowed<'a>(&'a mut dyn Translator);

impl<E: Translator> Translator for Timed<E> {
    fn translate(&mut self, from: Lang, to: Lang, source: &str, committed: &str, last: bool) -> Result<Translation, String> {
        self.time(|e| e.translate(from, to, source, committed, last))
    }
}

impl Translator for Borrowed<'_> {
    fn translate(&mut self, from: Lang, to: Lang, source: &str, committed: &str, last: bool) -> Result<Translation, String> {
        self.0.translate(from, to, source, committed, last)
    }
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).map(|x| x.round())
}

fn mean(v: Vec<f64>) -> Option<f64> {
    (!v.is_empty()).then(|| (v.iter().sum::<f64>() / v.len() as f64).round())
}

fn summary(items: &[Item], runs: &[Run], direction: Lang) -> serde_json::Value {
    let of: Vec<(&Item, &Run)> = items.iter().zip(runs).filter(|(i, _)| i.from == direction).collect();
    if of.is_empty() {
        return json!(null);
    }
    let pairs: Vec<(&str, &str)> = of.iter().map(|(i, r)| (r.translation.as_str(), i.reference.as_str())).collect();
    let lag = |voice: bool| {
        median(of.iter().filter_map(|(i, r)| metrics::laal(if voice { &r.voice_at } else { &r.text_at }, r.speech_ms, text::units(&i.reference).len())).collect())
    };
    let compute: f64 = of.iter().map(|(_, r)| r.compute_ms).sum();
    let audio: f64 = of.iter().map(|(_, r)| r.audio_ms).sum();
    json!({
        "sentences": of.len(),
        "bleu": (metrics::bleu(&pairs) * 10.0).round() / 10.0,
        "chrf": (metrics::chrf(&pairs) * 10.0).round() / 10.0,
        "median_first_text_ms": median(of.iter().filter_map(|(_, r)| r.first_text_ms).collect()),
        "median_first_audio_ms": median(of.iter().filter_map(|(_, r)| r.first_audio_ms).collect()),
        "median_text_lag_ms": lag(false),
        "yaal_ms": mean(of.iter().filter_map(|(i, r)| metrics::yaal(&r.text_at, r.speech_ms, text::units(&i.reference).len())).collect()),
        "median_seen_lag_ms": median(of.iter().filter_map(|(i, r)| metrics::laal(&r.seen_at, r.speech_ms, text::units(&i.reference).len())).collect()),
        "open_words": of.iter().map(|(_, r)| r.open).sum::<usize>(), "open_changed": of.iter().map(|(_, r)| r.changed).sum::<usize>(),
        "median_voice_lag_ms": lag(true),
        "median_voice_tail_ms": median(of.iter().filter_map(|(_, r)| r.voice_tail_ms).collect()),
        "real_time_factor": (compute / audio * 1000.0).round() / 1000.0,
        "worst_step_ms": of.iter().map(|(_, r)| r.worst_step_ms).fold(0.0, f64::max).round(),
    })
}

/// Where in the sound an earlier run's log stops, milliseconds. Lines that are
/// no JSON were cut off and do not count
fn logged_until(log: &[u8]) -> f64 {
    let (mut from, mut until) = (0.0, 0.0f64);
    for line in log.split(|&b| b == b'\n').filter_map(|l| serde_json::from_slice::<serde_json::Value>(l).ok()) {
        if let Some(at) = line["begins_at"].as_f64() {
            from = at;
        }
        if let Some(at) = line["step"]["at"].as_f64() {
            until = until.max(from + at);
        }
    }
    until
}

#[allow(clippy::too_many_arguments)]
fn live_session(items: &[Item], data: &std::path::Path, settings: Settings, asr: &str, mt: &str, gap_ms: usize, step_ms: usize, seconds: f64, out: Option<String>, check: Option<(&str, Pace)>, stream: bool, log: Option<(String, Option<String>)>) -> Result<(), String> {
    let dir = data.parent().map(PathBuf::from).unwrap_or_default();
    let sentences = items.iter().map(|i| samples(&std::fs::read(dir.join(&i.audio)).map_err(|e| format!("{}: {e}", i.id))?)).collect::<Result<Vec<_>, String>>()?;
    let program = |e: &str| Process::start(e.strip_prefix("cmd:").ok_or("--live needs cmd: engines")?);
    let settings = Settings { mine: items.first().ok_or("no sentences")?.to, voice: false, ..settings };
    // --check: a larger recogniser that corrects the first one, on a chip of its own
    // --stream: a recogniser that writes as it hears, never cut
    let ears: Box<dyn Listen> = match check {
        _ if stream => Box::new(Follower::new(&settings, program(asr)?)),
        Some((large, pace)) => Box::new(Ears::new(&settings, Checked::new(program(asr)?, program(large)?, pace))),
        None => Box::new(Ears::new(&settings, program(asr)?)),
    };
    let mt = program(mt)?;
    let l = match log {
        None => live::run(settings, Either(ears), mt, &sentences, gap_ms, step_ms, seconds, live::Notes::default())?,
        Some((log, state)) => {
            let from_ms = logged_until(&std::fs::read(&log).unwrap_or_default());
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&log).map_err(|e| format!("{log}: {e}"))?;
            let (tell, lines) = std::sync::mpsc::channel::<serde_json::Value>();
            // a thread of its own: the disk must not slow what is measured
            let writer = std::thread::spawn(move || -> std::io::Result<()> {
                for mut line in lines {
                    line["unix_ms"] = json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64));
                    line["phone"] = json!(state.as_ref().and_then(|s| std::fs::read_to_string(s).ok()).and_then(|s| s.lines().last().map(str::to_string)));
                    // a line cut off by a break ends here
                    file.write_all(format!("\n{line}\n").as_bytes())?;
                    file.sync_data()?;
                }
                Ok(())
            });
            let _ = tell.send(json!({"begins_at": from_ms, "args": std::env::args().collect::<Vec<_>>()}));
            let line = |v| drop(tell.send(v));
            let l = live::run(settings, Either(ears), mt, &sentences, gap_ms, step_ms, seconds, live::Notes { from_ms, line: &line });
            if l.is_ok() {
                let _ = tell.send(json!({"whole": true}));
            }
            drop(tell);
            writer.join().map_err(|_| "the log's writer failed")?.map_err(|e| format!("{log}: {e}"))?;
            l?
        }
    };
    let round = |v: Option<f64>| v.map(f64::round);
    let units = |s: &live::Said| text::units(&items[s.item].reference).len();
    // a word's place is reckoned evenly over its sentence: over a whole talk that means nothing
    let short = |s: &&live::Said| s.end - s.start <= 30_000.0;
    let delays: Vec<f64> = l.said.iter().filter(short).flat_map(|s| s.delays(units(s))).collect();
    let first: Vec<f64> = l.said.iter().filter(short).filter_map(live::Said::first).collect();
    let seen: Vec<f64> = l.said.iter().filter(short).flat_map(|s| s.seen(units(s))).collect();
    let first_seen: Vec<f64> = l.said.iter().filter(short).filter_map(|s| s.seen.first().map(|at| at - s.start)).collect();
    let mut minutes: Vec<Vec<f64>> = Vec::new();
    for s in l.said.iter().filter(short) {
        let m = (s.start / 60_000.0) as usize;
        minutes.resize(minutes.len().max(m + 1), Vec::new());
        minutes[m].extend(s.delays(units(s)));
    }
    let behind: Vec<f64> = l.behind.iter().map(|b| b.1).collect();
    let mut by_minute: Vec<Vec<f64>> = Vec::new();
    for (at, b) in &l.behind {
        let m = (at / 60_000.0) as usize;
        by_minute.resize(by_minute.len().max(m + 1), Vec::new());
        by_minute[m].push(*b);
    }
    let whole = l.said.last().map_or(1.0, |s| s.end.max(1.0));
    let references: Vec<&str> = items.iter().map(|i| i.reference.as_str()).collect();
    let (bleu, chrf) = live::quality(&l.said, &references);
    let times = |v: &[f64]| json!({"steps": v.len(), "median_ms": round(live::quantile(v, 0.5)), "p90_ms": round(live::quantile(v, 0.9))});
    let report = json!({
        "sentences": l.said.len(),
        "delay_median_ms": round(live::quantile(&delays, 0.5)), "delay_p90_ms": round(live::quantile(&delays, 0.9)),
        "seen_median_ms": round(live::quantile(&seen, 0.5)), "seen_p90_ms": round(live::quantile(&seen, 0.9)),
        "first_seen_median_ms": round(live::quantile(&first_seen, 0.5)), "open_words": l.open, "open_changed": l.changed,
        "first_text_median_ms": round(live::quantile(&first, 0.5)), "first_text_p90_ms": round(live::quantile(&first, 0.9)),
        "delay_by_minute_ms": minutes.iter().map(|m| round(live::quantile(m, 0.5))).collect::<Vec<_>>(),
        "behind_median_ms": round(live::quantile(&behind, 0.5)), "behind_p90_ms": round(live::quantile(&behind, 0.9)),
        "behind_most_ms": round(live::quantile(&behind, 1.0)), "longest_wait_ms": l.longest_wait.round(),
        "behind_by_minute_ms": by_minute.iter().map(|m| [round(live::quantile(m, 0.5)), round(live::quantile(m, 0.9))]).collect::<Vec<_>>(),
        "busy": {"recognise": (l.recognise.iter().sum::<f64>() / whole).max(0.0), "translate": (l.translate.iter().sum::<f64>() / whole).max(0.0)},
        "recognise": times(&l.recognise), "translate": times(&l.translate), "skipped": l.skipped, "taken_back": l.taken_back,
        "bleu": (bleu * 10.0).round() / 10.0, "chrf": (chrf * 10.0).round() / 10.0,
    });
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    if let Some(out) = out {
        let said: Vec<_> = l.said.iter().map(|s| json!({"id": items[s.item].id, "src": items[s.item].source, "heard": s.heard, "mt": s.translation, "ref": items[s.item].reference, "start": s.start, "end": s.end, "at": s.at})).collect();
        std::fs::write(&out, json!({"live": report, "said": said, "behind": l.behind, "heard": l.heard, "solid": l.solid, "steps": l.steps}).to_string()).map_err(|e| format!("{out}: {e}"))?;
    }
    Ok(())
}

fn bench(args: &[String]) -> Result<(), String> {
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let number = |name: &str, or: usize| value(name).map_or(Ok(or), |v| v.parse().map_err(|_| format!("{name}: not a number")));
    let data = PathBuf::from(value("--data").ok_or(HELP)?);
    let mt = value("--mt").ok_or(HELP)?;
    let asr = value("--asr").unwrap_or_else(|| "oracle".into());
    let policy = Policy::parse(&value("--policy").unwrap_or_else(|| "agree".into())).ok_or(HELP)?;
    let chunk_ms = number("--chunk-ms", 500)?;
    let limit = number("--limit", usize::MAX)?;
    let settings = Settings { policy, source_hold: number("--source-hold", 1)?, settle_ms: number("--settle-ms", 200)?, later_ms: number("--check-wait", 1500)? as u64, steady: args.iter().any(|a| a == "--steady"), pause_ms: number("--pause-ms", 600)?, most_ms: number("--most-ms", 10_000)?, ..Settings::default() };
    let lines = std::fs::read_to_string(&data).map_err(|e| format!("{}: {e}", data.display()))?;
    let items: Vec<Item> = lines.lines().take(limit).map(|l| serde_json::from_str(l).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    if let Some(seconds) = value("--live") {
        let seconds = seconds.parse().map_err(|_| "--live: not a number")?;
        let pace = Pace { every_ms: number("--check-every", 2500)?, ahead_ms: number("--check-ahead", 600)? };
        let check = value("--check");
        let check = check.as_deref().map(|c| (c, pace));
        return live_session(&items, &data, settings, &asr, &mt, number("--gap-ms", 800)?, chunk_ms, seconds, value("--out"), check, args.iter().any(|a| a == "--stream"), value("--log").map(|l| (l, value("--state"))));
    }
    let mut voice: Box<dyn Speaker> = match value("--tts") {
        Some(t) => Box::new(Process::start(t.strip_prefix("cmd:").ok_or(HELP)?)?),
        None => Box::new(Assumed { first_ms: 150.0 }),
    };
    let dir = data.parent().map(PathBuf::from).unwrap_or_default();
    let started = Instant::now();
    // --free: as if computing took no time, to see what the policy alone waits
    let free = args.iter().any(|a| a == "--free");
    let clock = || if free { 0.0 } else { started.elapsed().as_secs_f64() * 1000.0 };
    let mut runs = Vec::new();
    let (asr_time, mt_time) = (Rc::new(Cell::new((0.0, 0))), Rc::new(Cell::new((0.0, 0))));
    // one translator for all of them: each sentence ends with its last words, which clear it
    let mut engine = translator(&mt)?;
    for item in &items {
        let pcm = samples(&std::fs::read(dir.join(&item.audio)).map_err(|e| format!("{}: {e}", item.id))?)?;
        let recogniser = match asr.as_str() {
            "oracle" => Asr::Oracle(Oracle::new(&item.source, &pcm)),
            e => match e.strip_prefix("cmd:") {
                Some(command) => Asr::Program(Process::start(command)?),
                None => Asr::Server(llama::Asr::new(e)?),
            },
        };
        // both directions are measured: "mine" is whichever this is not
        let settings = Settings { mine: item.to, ..settings };
        let mut session = Session::new(settings, Timed(recogniser, asr_time.clone()), Timed(Borrowed(engine.as_mut()), mt_time.clone()));
        let run = sim::run(&mut session, voice.as_mut(), &pcm, chunk_ms, &clock).map_err(|e| format!("{}: {e}", item.id))?;
        eprintln!("{} first audio {:?} ms: {}", item.id, run.first_audio_ms.map(f64::round), run.translation);
        runs.push(run);
    }
    let report = json!({
        "policy": value("--policy").unwrap_or_else(|| "agree".into()),
        "chunk_ms": chunk_ms,
        "asr": asr,
        "recognise": {"ms": asr_time.get().0.round(), "calls": asr_time.get().1},
        "translate": {"ms": mt_time.get().0.round(), "calls": mt_time.get().1},
        "voice": if value("--tts").is_some() { "measured" } else { "assumed: 150 ms to first sound, 350 ms a word, 220 ms a character" },
        "en-zh": summary(&items, &runs, Lang::En),
        "zh-en": summary(&items, &runs, Lang::Zh),
    });
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    if let Some(out) = value("--out") {
        let hypotheses: Vec<_> = items
            .iter()
            .zip(&runs)
            .map(|(i, r)| json!({"id": i.id, "src": i.source, "heard": r.source, "mt": r.translation, "ref": i.reference, "first_audio_ms": r.first_audio_ms, "text_at_ms": r.text_at}))
            .collect();
        let whole = json!({"summary": report, "sentences": hypotheses});
        std::fs::write(&out, whole.to_string()).map_err(|e| format!("{out}: {e}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match bench(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oracle_says_each_word_once_across_segments() {
        let mut pcm = vec![0i16; 8000];
        pcm.extend(vec![3000; 160_000]);
        let source = "one two three four five six seven eight nine ten";
        let mut oracle = Oracle::new(source, &pcm);
        let first = oracle.recognise(0, &pcm[8000..88_000], false).unwrap().text;
        let second = oracle.recognise(1, &pcm[88_000..], false).unwrap().text;
        assert_eq!(format!("{first} {second}"), source);
    }

    #[test]
    fn a_broken_off_log_is_gone_on_with_after_its_last_whole_line() {
        let log = b"\n{\"begins_at\":0.0}\n\n{\"step\":{\"at\":500.0}}\n\n{\"step\":{\"at\":90";
        assert_eq!(logged_until(log), 500.0);
        let again = [&log[..], b"\n{\"begins_at\":500.0}\n\n{\"step\":{\"at\":250.0}}\n"].concat();
        assert_eq!(logged_until(&again), 750.0);
        assert_eq!(logged_until(b""), 0.0);
    }

    #[test]
    fn a_cut_off_file_is_an_error_or_what_there_is() {
        let whole = llama::wav(&[1, 2, 3]);
        assert_eq!(samples(&whole).unwrap(), [1, 2, 3]);
        for n in 0..whole.len() {
            let _ = samples(&whole[..n]);
        }
    }
}

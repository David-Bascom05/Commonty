//! A session in real time, for measuring: audio arrives as it would from the
//! microphone, listening and translating run at once, each in a thread of its
//! own, and every translated word is timed where it lands. What the two take
//! from each other (memory, heat) is in the result, unlike in `sim`.

use crate::audio::{self, RATE};
use crate::engines::Translator;
use crate::session::{Event, Interpreter, Listen, Phrase, Settings};
use crate::sim::Sight;
use crate::{metrics, text};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// One sentence of the stream and what became of it. Times are milliseconds
/// from the start of the stream.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub item: usize,
    /// where its recording begins; the room is heard before the speech
    pub from: f64,
    pub start: f64,
    pub end: f64,
    pub heard: String,
    pub translation: String,
    /// when each translated unit stood on the screen
    pub at: Vec<f64>,
    /// and when a unit was first seen in its place, though it may have changed
    pub seen: Vec<f64>,
}

impl Said {
    /// How long after its place in the speech each unit came
    pub fn delays(&self, reference_units: usize) -> Vec<f64> {
        self.after(&self.at, reference_units)
    }

    /// The same for when each was first seen
    pub fn seen(&self, reference_units: usize) -> Vec<f64> {
        self.after(&self.seen, reference_units)
    }

    fn after(&self, times: &[f64], reference_units: usize) -> Vec<f64> {
        let each = (self.end - self.start) / times.len().max(reference_units).max(1) as f64;
        times.iter().enumerate().map(|(i, at)| at - self.start - i as f64 * each).collect()
    }

    pub fn first(&self) -> Option<f64> {
        self.at.first().map(|at| at - self.start)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Live {
    pub said: Vec<Said>,
    /// each step's time, milliseconds
    pub recognise: Vec<f64>,
    pub translate: Vec<f64>,
    /// what was heard and overtaken by later words before it was translated
    pub skipped: usize,
    /// segments whose words on screen are not the translation at its end
    pub taken_back: usize,
    /// for each time words turned solid: when, and how long after the word of
    /// the speaker's they answer to was first heard. It needs no transcript,
    /// and leaves out how long the recogniser took to write that word
    pub behind: Vec<(f64, f64)>,
    /// every hearing that brought something new: when in the sound, how many
    /// words stood in its segment, and when it was ready
    pub heard: Vec<(f64, usize, f64)>,
    /// when words turned solid, and how many
    pub solid: Vec<(f64, usize)>,
    /// the longest that words already heard waited with nothing of ours
    /// coming, from the first of them on
    pub longest_wait: f64,
    /// every translation on the way, so that a wait can be looked into
    pub steps: Vec<Step>,
    /// words shown while still open, and how many of those were then changed
    pub open: usize,
    pub changed: usize,
}

/// A run that may break off: where in the sound it begins, and who is told
/// each thing as it happens. Times are from the start of this run
pub struct Notes<'a> {
    pub from_ms: f64,
    pub line: &'a (dyn Fn(serde_json::Value) + Sync),
}

impl Default for Notes<'_> {
    fn default() -> Self {
        Notes { from_ms: 0.0, line: &|_| {} }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Step {
    pub at: f64,
    pub segment: u64,
    pub heard: String,
    /// solid by then, and what the translator had written after it
    pub solid: String,
    pub open: String,
}

/// `Live`'s `behind`, `solid` and `longest_wait`
type Behind = (Vec<(f64, f64)>, Vec<(f64, usize)>, f64);

struct Waiting {
    phrases: VecDeque<(Phrase, usize)>,
    skipped: usize,
    over: bool,
}

/// Plays `sentences` one after another, `gap_ms` apart, for `seconds` or once
/// through. A step begins every `step_ms`, or when the last one is done.
#[allow(clippy::too_many_arguments)]
pub fn run<L: Listen, T: Translator + Send>(
    settings: Settings,
    mut ears: L,
    mt: T,
    sentences: &[Vec<i16>],
    gap_ms: usize,
    step_ms: usize,
    seconds: f64,
    notes: Notes,
) -> Result<Live, String> {
    let ms = |samples: usize| samples as f64 * 1000.0 / RATE as f64;
    let mut stream: Vec<i16> = Vec::new();
    let mut said: Vec<Said> = Vec::new();
    for item in 0.. {
        let whole = ms(stream.len()) >= seconds * 1000.0;
        if sentences.is_empty() || (if seconds > 0.0 { whole } else { item >= sentences.len() }) {
            break;
        }
        let item = item % sentences.len();
        let pcm = &sentences[item];
        let threshold = audio::Noise::of(pcm);
        let at = |n: Option<usize>, or: usize| ms(stream.len() + n.unwrap_or(or));
        said.push(Said { item, from: ms(stream.len()), start: at(audio::speech_start(pcm, threshold), 0), end: at(audio::speech_end(pcm, threshold), pcm.len()), ..Said::default() });
        stream.extend_from_slice(pcm);
        // the room goes on between two people's sentences
        let quietest = pcm.chunks_exact(RATE / 50).min_by_key(|f| f.iter().map(|&x| i64::from(x).pow(2)).sum::<i64>()).unwrap_or(&[0]);
        stream.extend(quietest.iter().chain(quietest.iter().rev()).cycle().take(gap_ms * RATE / 1000));
    }
    let gone = ((notes.from_ms * RATE as f64 / 1000.0) as usize).min(stream.len());
    stream.drain(..gone);
    for s in &mut said {
        (s.from, s.start, s.end) = (s.from - ms(gone), s.start - ms(gone), s.end - ms(gone));
    }
    let waiting = Mutex::new(Waiting { phrases: VecDeque::new(), skipped: 0, over: false });
    let more = Condvar::new();
    let began = Instant::now();
    let now = || began.elapsed().as_secs_f64() * 1000.0;
    let mut out = Live::default();
    let poisoned = "a thread of the session failed";
    std::thread::scope(|scope| -> Result<(), String> {
        let translating = scope.spawn(|| -> Result<(Vec<Said>, Vec<f64>, usize, Behind, Vec<Step>, usize, usize), String> {
            let mut interpreter = Interpreter::new(Settings { voice: false, ..settings }, mt);
            let (mut times, mut taken_back) = (Vec::new(), 0);
            let (mut segment, mut place, mut shown) = (u64::MAX, 0, String::new());
            let mut sight = Sight::default();
            let mut steps = Vec::new();
            // where in the sound each of their words was first heard, and how many of ours answer to them
            let (mut places, mut solid, mut behind): (Vec<f64>, usize, Vec<(f64, f64)>) = Default::default();
            let (mut answered, mut longest_wait, mut waiting_since): (Vec<(f64, usize)>, f64, Option<f64>) = Default::default();
            loop {
                let (phrase, upto) = {
                    let mut w = waiting.lock().map_err(|_| poisoned)?;
                    loop {
                        if let Some(next) = w.phrases.pop_front() {
                            break next;
                        }
                        if w.over {
                            return Ok((said, times, taken_back, (behind, answered, longest_wait), steps, sight.open, sight.changed));
                        }
                        w = more.wait(w).map_err(|_| poisoned)?;
                    }
                };
                if phrase.segment != segment {
                    // the sentence whose sound it began in
                    segment = phrase.segment;
                    place = said.iter().rposition(|s| s.from <= ms(upto)).unwrap_or(0);
                    shown.clear();
                    places.clear();
                    solid = 0;
                }
                let words = text::units(&phrase.text).len();
                if words > places.len() {
                    waiting_since.get_or_insert(ms(upto));
                }
                places.resize(places.len().max(words), ms(upto));
                let from = now();
                let events = interpreter.take(&phrase)?;
                let at = now();
                times.push(at - from);
                let (had, mut all, mut open) = (solid, 0, String::new());
                for event in events {
                    match event {
                        Event::Show { new, .. } => {
                            shown += &new;
                            solid += text::units(&new).len();
                            said[place].at.extend(text::units(&new).iter().map(|_| at));
                        }
                        Event::Draft { text, whole, .. } => {
                            all = whole;
                            open.clone_from(&text);
                            sight.show(&format!("{shown}{text}"), at);
                        }
                        Event::Done { source, translation, .. } => {
                            said[place].seen.append(&mut sight.close(&translation));
                            taken_back += usize::from(shown != translation);
                            let s = &mut said[place];
                            for (all, part) in [(&mut s.heard, source), (&mut s.translation, translation)] {
                                *all = format!("{all} {}", part.trim()).trim().to_string();
                            }
                        }
                        Event::Heard { .. } | Event::Say { .. } => {}
                    }
                }
                let late = (solid > had && !places.is_empty()).then(|| {
                    let place = (solid * places.len()).div_ceil(all.max(solid)).clamp(1, places.len()) - 1;
                    at - places[place]
                });
                if steps.last().is_none_or(|s: &Step| s.heard != phrase.text || s.solid != shown) {
                    let step = Step { at, segment, heard: phrase.text.clone(), solid: shown.clone(), open };
                    (notes.line)(serde_json::json!({"step": step, "behind": late, "words": solid - had, "took": at - from}));
                    steps.push(step);
                }
                if let Some(late) = late {
                    behind.push((at, late));
                    answered.push((at, solid - had));
                }
                if solid > had || phrase.last {
                    // answered, or over with nothing to say to it
                    longest_wait = longest_wait.max(waiting_since.take().map_or(0.0, |since| at - since));
                }
            }
        });
        let (mut fed, step) = (0, step_ms.max(20) * RATE / 1000);
        let mut had = (u64::MAX, 0);
        let mut listen = || -> Result<(), String> {
            while fed < stream.len() {
                let due = ms((fed + step).min(stream.len()));
                if now() < due {
                    std::thread::sleep(Duration::from_secs_f64((due - now()).max(0.0) / 1000.0));
                }
                let upto = ((now() * RATE as f64 / 1000.0) as usize).clamp(fed, stream.len());
                ears.push(&stream[fed..upto]);
                fed = upto;
                let from = now();
                if let Some(phrase) = ears.hear(fed == stream.len())? {
                    out.recognise.push(now() - from);
                    let words = (phrase.segment, text::units(&phrase.text).len());
                    if words != had {
                        let heard = (ms(fed), words.1, now());
                        (notes.line)(serde_json::json!({ "heard": heard }));
                        out.heard.push(heard);
                        had = words;
                    }
                    let mut w = waiting.lock().map_err(|_| poisoned)?;
                    // only the newest words of a segment are worth translating
                    if w.phrases.back().is_some_and(|(p, _)| p.segment == phrase.segment && !p.last) {
                        w.phrases.pop_back();
                        w.skipped += 1;
                    }
                    w.phrases.push_back((phrase, fed));
                    more.notify_one();
                }
            }
            Ok(())
        };
        let heard = listen();
        if let Ok(mut w) = waiting.lock() {
            w.over = true;
        }
        more.notify_one();
        let done = translating.join().map_err(|_| poisoned)??;
        heard?;
        (out.said, out.translate, out.taken_back, (out.behind, out.solid, out.longest_wait), out.steps, out.open, out.changed) = done;
        Ok(())
    })?;
    out.skipped = waiting.into_inner().map_err(|_| poisoned)?.skipped;
    Ok(out)
}

/// The value a share `q` of the sorted values lies under
pub fn quantile(values: &[f64], q: f64) -> Option<f64> {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(((v.len() as f64 * q) as usize).min(v.len().saturating_sub(1))).copied()
}

/// BLEU and chrF of what was said against each sentence's reference
pub fn quality(said: &[Said], references: &[&str]) -> (f64, f64) {
    let pairs: Vec<(&str, &str)> = said.iter().map(|s| (s.translation.as_str(), references[s.item])).collect();
    (metrics::bleu(&pairs), metrics::chrf(&pairs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::{tone, Echo, Script};
    use crate::session::Ears;

    #[test]
    fn every_word_is_placed_in_its_sentence_and_none_taken_back() {
        let mut pcm = vec![0; RATE / 10];
        pcm.extend(tone(600));
        let settings = Settings { pause_ms: 100, ..Settings::default() };
        let live = run(settings, Ears::new(&settings, Script("我们明")), Echo, &[pcm.clone(), pcm], 200, 50, 0.0, Notes::default()).unwrap();
        assert_eq!(live.said.len(), 2);
        assert_eq!(live.taken_back, 0);
        for s in &live.said {
            assert_eq!(s.at.len(), text::units(&s.translation).len());
            assert_eq!(text::units(&s.translation).len(), 3, "{live:?}");
            assert!(s.first().unwrap() > 0.0 && s.at.windows(2).all(|w| w[0] <= w[1]));
        }
        assert!(live.said[1].at[0] > live.said[1].start);
    }

    #[test]
    fn an_engine_that_fails_ends_the_session() {
        struct Broken;
        impl Translator for Broken {
            fn translate(&mut self, _: crate::Lang, _: crate::Lang, _: &str, _: &str, _: bool) -> Result<crate::engines::Translation, String> {
                Err("broken".into())
            }
        }
        assert_eq!(run(Settings::default(), Ears::new(&Settings::default(), Script("我们明天")), Broken, &[tone(500)], 100, 50, 0.0, Notes::default()).unwrap_err(), "broken");
    }

    #[test]
    fn quantiles() {
        assert_eq!(quantile(&[3.0, 1.0, 2.0], 0.5), Some(2.0));
        assert_eq!(quantile(&[1.0], 0.9), Some(1.0));
        assert_eq!(quantile(&[], 0.5), None);
    }
}

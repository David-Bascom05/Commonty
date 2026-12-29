//! Speaking the translations: the interface the phone's voice stands behind
//! (our own can take its place), and the queue of what is to be said.
//! Committed words only, in the pieces the engine gives, none twice
use crate::{code, unsaid};
use commonty_translate::Lang;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use zeroize::Zeroize;

/// Where a voice is heard
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Earbuds,
    /// the phone's own
    Speaker,
}

const OUTS: [Out; 2] = [Out::Earbuds, Out::Speaker];

/// One thing to say
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Utterance {
    pub id: u64,
    pub text: String,
    /// a `Tongue`'s code
    pub lang: &'static str,
    pub out: Out,
    /// in hundredths of the voice's own speed
    pub speed: u32,
    /// how long after the first of its sound its first words were final
    pub after_ms: u64,
    /// and how long they then waited for what was being said
    pub waited_ms: u64,
    /// a line the person asked to hear again, also after the talk
    pub again: bool,
}

/// The phone's side of speaking. `say` starts an utterance and returns at
/// once; how it goes comes back as `Translate::playing` and `Translate::said`.
/// It never says anything with a voice that needs the network, and never
/// plays on the speaker what was meant for earbuds
pub trait Voice: Send + Sync {
    /// Can this phone speak at all
    fn can(&self) -> bool;
    /// No voice for `lang`, a `Tongue`'s code, that works without the network
    fn missing(&self, lang: &'static str) -> bool;
    fn earbuds(&self) -> bool;
    fn say(&self, utterance: &Utterance);
    /// Utterance `id`, being said now, goes on at `speed`
    fn pace(&self, id: u64, speed: u32);
    /// Silent now, and what was being said is dropped
    fn hush(&self);
    /// The system's voice settings, to install one
    fn settings(&self);
}

/// The voice is behind the text by so much: the screen says so
pub const LATE: Duration = Duration::from_secs(8);

/// The most in ordinary talk, in hundredths of the voice's own speed; reached
/// when a piece has waited for `CATCH_UP`, or takes `MUCH` to say: a long one
/// keeps its own last words waiting
pub const NORMAL: u32 = 130;
/// The most when the person chose Faster, and for a voice that is still behind
/// at `NORMAL`: from `FAR` waited, wholly at twice that. Dense talk has more
/// words than `NORMAL` can say, and none may be left out
pub const FASTEST: u32 = 150;
const FAR: Duration = Duration::from_secs(2);
const CATCH_UP: Duration = Duration::from_secs(1);
/// Up to `LITTLE` a piece is said at the voice's own speed
const LITTLE: Duration = Duration::from_millis(500);
const MUCH: Duration = Duration::from_millis(1500);

/// Waiting pieces are joined up to about here, in bytes: Android takes 4,000
/// characters at once, and what comes later may need another speed
const MOST: usize = 600;

fn speed(waited: Duration, takes: Duration, faster: bool) -> u32 {
    let part = |most: u32, of: Duration, whole: Duration| most * of.min(whole).as_millis() as u32 / whole.as_millis() as u32;
    let most = if faster { FASTEST } else { NORMAL };
    let usual = 100 + part(most - 100, waited, CATCH_UP).max(part(most - 100, takes.saturating_sub(LITTLE), MUCH - LITTLE));
    // what waited so long goes at `most` already
    (usual + part(FASTEST - NORMAL, waited.saturating_sub(FAR), FAR)).min(FASTEST)
}

/// About how long `text` takes to say at the voice's own speed
/// (docs/design/translator-live.md, The voice behind the talk)
fn takes(text: &str, lang: Lang) -> Duration {
    match lang {
        Lang::En => Duration::from_millis(430) * text.split_whitespace().count() as u32,
        Lang::Zh => Duration::from_millis(240) * text.chars().filter(|c| c.is_alphanumeric()).count() as u32,
    }
}

type Pieces = VecDeque<(String, Lang, Instant, u64)>;

#[derive(Default)]
struct Waiting {
    pieces: Pieces,
    /// a line asked for again: the next thing said there
    again: Option<(String, &'static str)>,
    /// the utterance being said there, how long it had waited and takes
    busy: Option<(u64, Duration, Duration)>,
}

#[derive(Default)]
pub struct Queue {
    // how much of each line's committed translation has been taken
    taken: HashMap<u64, usize>,
    outs: [Waiting; 2],
    next: u64,
    /// the person chose Faster
    faster: bool,
}

impl Queue {
    /// What of line `line`'s committed translation is new, taken once: the
    /// committed words only grow
    pub fn piece(&mut self, line: u64, solid: &str) -> Option<String> {
        let taken = self.taken.entry(line).or_default();
        let new = solid.get(*taken..)?;
        if new.is_empty() {
            return None;
        }
        *taken = solid.len();
        (!new.trim().is_empty()).then(|| new.to_string())
    }

    pub fn add(&mut self, out: Out, text: String, lang: Lang, now: Instant, after_ms: u64) {
        self.outs[out as usize].pieces.push_back((text, lang, now, after_ms));
    }

    /// `text` again, as soon as what is being said there is over; the last one
    /// asked for, and slowly: it was not understood the first time
    pub fn again(&mut self, out: Out, text: String, lang: &'static str) {
        if let Some((mut old, _)) = self.outs[out as usize].again.replace((text, lang)) {
            old.zeroize();
        }
    }

    /// What to say now: for each output that is free, what waits in one
    /// language, together, and the faster the longer it waited or the more it
    /// is. Nothing that means something is left out
    pub fn ready(&mut self, now: Instant) -> Vec<Utterance> {
        let mut ready = Vec::new();
        for out in OUTS {
            let w = &mut self.outs[out as usize];
            if w.busy.is_some() {
                continue;
            }
            if let Some((text, lang)) = w.again.take() {
                self.next += 1;
                w.busy = Some((self.next, Duration::ZERO, Duration::ZERO));
                ready.push(Utterance { id: self.next, text, lang, out, speed: 100, after_ms: 0, waited_ms: 0, again: true });
                continue;
            }
            let Some((text, lang, since, after_ms)) = next(&mut w.pieces) else { continue };
            self.next += 1;
            let (waited, takes) = (now.saturating_duration_since(since), takes(&text, lang));
            w.busy = Some((self.next, waited, takes));
            let speed = speed(waited, takes, self.faster);
            ready.push(Utterance { id: self.next, text, lang: code(lang), out, speed, after_ms, waited_ms: waited.as_millis() as u64, again: false });
        }
        ready
    }

    /// The person's choice, from now on; what is being said changes to these
    /// speeds
    pub fn pace(&mut self, faster: bool) -> Vec<(u64, u32)> {
        if std::mem::replace(&mut self.faster, faster) == faster {
            return Vec::new();
        }
        self.outs.iter().filter_map(|w| w.busy).map(|(id, waited, takes)| (id, speed(waited, takes, faster))).collect()
    }

    /// Whether something has waited longer than `LATE`
    pub fn late(&self, now: Instant) -> bool {
        self.outs.iter().any(|w| w.pieces.front().is_some_and(|p| now.saturating_duration_since(p.2) > LATE))
    }

    /// Utterance `id` is over, or so nearly that the next may be made
    pub fn done(&mut self, id: u64) {
        for w in &mut self.outs {
            if w.busy.is_some_and(|b| b.0 == id) {
                w.busy = None;
            }
        }
    }

    /// Nothing more is said on `out`
    pub fn hush(&mut self, out: Out) {
        let w = &mut self.outs[out as usize];
        drop_all(&mut w.pieces);
        if let Some((mut again, _)) = w.again.take() {
            again.zeroize();
        }
        w.busy = None;
    }

    /// A new talk, or none: nothing waits, and line numbers start over
    pub fn clear(&mut self) {
        OUTS.into_iter().for_each(|o| self.hush(o));
        self.taken.clear();
    }
}

// What waits in one language, together, as it is said (`unsaid`)
fn next(pieces: &mut Pieces) -> Option<(String, Lang, Instant, u64)> {
    while let Some((mut text, lang, since, after_ms)) = pieces.pop_front() {
        while text.len() < MOST && pieces.front().is_some_and(|p| p.1 == lang) {
            if let Some((mut more, ..)) = pieces.pop_front() {
                text.push_str(&more);
                more.zeroize();
            }
        }
        let mut said = unsaid::said(&text, lang);
        text.zeroize();
        if unsaid::something(&said) {
            return Some((said, lang, since, after_ms));
        }
        said.zeroize();
    }
    None
}

fn drop_all(pieces: &mut Pieces) {
    pieces.iter_mut().for_each(|p| p.0.zeroize());
    pieces.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_taken_once() {
        let mut q = Queue::default();
        assert_eq!(q.piece(0, "Hello,").as_deref(), Some("Hello,"));
        assert_eq!(q.piece(0, "Hello,"), None);
        assert_eq!(q.piece(0, "Hello, there").as_deref(), Some(" there"));
        assert_eq!(q.piece(1, "Hello").as_deref(), Some("Hello"));
        assert_eq!(q.piece(0, ""), None);
    }

    #[test]
    fn one_at_a_time_on_each_output_and_what_waits_goes_together() {
        let (mut q, now) = (Queue::default(), Instant::now());
        q.add(Out::Earbuds, "one".into(), Lang::En, now, 1100);
        let first = q.ready(now);
        assert_eq!(first.len(), 1);
        q.add(Out::Earbuds, " two".into(), Lang::En, now, 900);
        q.add(Out::Earbuds, " three".into(), Lang::En, now, 800);
        q.add(Out::Speaker, "一".into(), Lang::Zh, now, 0);
        // the earbuds are busy; the speaker is its own
        let other = q.ready(now);
        assert_eq!((other.len(), other[0].out), (1, Out::Speaker));
        q.done(first[0].id);
        let next = q.ready(now + Duration::from_millis(300)).remove(0);
        assert_eq!(next.text, " two three");
        // the first words' delay is what is told
        assert_eq!((next.after_ms, next.waited_ms), (900, 300));
    }

    #[test]
    fn nothing_is_dropped_however_long_it_waited() {
        let (mut q, now) = (Queue::default(), Instant::now());
        q.add(Out::Speaker, "first".into(), Lang::En, now, 0);
        let first = q.ready(now).remove(0);
        assert_eq!(first.speed, 100);
        q.add(Out::Speaker, " old".into(), Lang::En, now, 0);
        let later = now + LATE + Duration::from_secs(60);
        assert!(q.late(later) && !q.late(now));
        q.done(first.id);
        let old = q.ready(later).remove(0);
        assert_eq!((old.text.as_str(), old.speed), (" old", FASTEST));
        assert!(!q.late(later));
    }

    #[test]
    fn much_to_say_is_said_faster_though_it_did_not_wait() {
        let now = Instant::now();
        let speed = |text: &str, lang| {
            let mut q = Queue::default();
            q.add(Out::Speaker, text.into(), lang, now, 0);
            q.ready(now).remove(0).speed
        };
        assert_eq!(speed(" Yes.", Lang::En), 100);
        assert_eq!(speed("好的。", Lang::Zh), 100);
        let some = speed(" to the station", Lang::En);
        assert!(100 < some && some < NORMAL, "{some}");
        assert_eq!(speed(" to the station near the river", Lang::En), NORMAL);
        assert_eq!(speed("到河边的那个车站去", Lang::Zh), NORMAL);
    }

    #[test]
    fn only_a_voice_far_behind_goes_over_the_normal_speed_unless_faster_is_chosen() {
        let ms = Duration::from_millis;
        let long = ms(9_000);
        assert_eq!([0, 1_000, 2_000].map(|w| speed(ms(w), long, false)), [NORMAL; 3]);
        assert_eq!([3_000, 4_000, 60_000].map(|w| speed(ms(w), ms(0), false)), [140, FASTEST, FASTEST]);
        assert_eq!([0, 500, 1_000, 60_000].map(|w| speed(ms(w), ms(0), true)), [100, 125, FASTEST, FASTEST]);
        assert_eq!(speed(ms(0), long, true), FASTEST);
    }

    #[test]
    fn a_change_of_speed_reaches_what_is_being_said() {
        let (mut q, now) = (Queue::default(), Instant::now());
        q.add(Out::Earbuds, " to the station near the river".into(), Lang::En, now, 0);
        let u = q.ready(now).remove(0);
        assert_eq!(u.speed, NORMAL);
        assert_eq!(q.pace(false), []);
        assert_eq!(q.pace(true), [(u.id, FASTEST)]);
        assert_eq!(q.pace(false), [(u.id, NORMAL)]);
        q.done(u.id);
        assert_eq!(q.pace(true), []);
        // and what comes next
        q.add(Out::Earbuds, " past the bank and the old bridge".into(), Lang::En, now, 0);
        assert_eq!(q.ready(now).remove(0).speed, FASTEST);
    }

    #[test]
    fn a_line_asked_for_again_is_next_whole_and_slowly_and_nothing_else_is_lost() {
        let (mut q, now) = (Queue::default(), Instant::now());
        q.add(Out::Earbuds, "now".into(), Lang::En, now, 0);
        let first = q.ready(now).remove(0);
        q.add(Out::Earbuds, " later".into(), Lang::En, now, 0);
        q.again(Out::Earbuds, "the one before".into(), "en");
        // tapped on another: only that one
        q.again(Out::Earbuds, "take the second street on the left".into(), "en");
        assert_eq!(q.ready(now), []);
        q.done(first.id);
        let again = q.ready(now + LATE).remove(0);
        assert_eq!((again.text.as_str(), again.speed, again.again), ("take the second street on the left", 100, true));
        assert_eq!(q.pace(true), [(again.id, 100)]);
        q.done(again.id);
        let rest = q.ready(now + LATE).remove(0);
        assert_eq!((rest.text.as_str(), rest.again), (" later", false));
        q.done(rest.id);
        q.again(Out::Earbuds, "gone".into(), "en");
        q.clear();
        assert_eq!(q.ready(now), []);
    }

    #[test]
    fn a_piece_is_never_longer_than_the_voice_takes() {
        let (mut q, now) = (Queue::default(), Instant::now());
        let word = " something".to_string();
        for _ in 0..1000 {
            q.add(Out::Speaker, word.clone(), Lang::En, now, 0);
        }
        let mut said = String::new();
        while let Some(u) = q.ready(now).pop() {
            assert!(u.text.len() < MOST + word.len());
            said += &u.text;
            q.done(u.id);
        }
        assert_eq!(said, word.repeat(1000));
    }

    // Three minutes without a pause, more than the voice can say at its own
    // speed: 2.7 words a second, each final 1.7 s later, 0.43 s to say (as in
    // docs/design/translator-live.md, The voice behind the talk)
    #[test]
    fn in_talk_without_a_pause_the_voice_stays_near_and_says_every_word() {
        let (mut q, from) = (Queue::default(), Instant::now());
        let at = |s: f64| from + Duration::from_secs_f64(s);
        let last = 486;
        let (mut word, mut now, mut said, mut furthest) = (0, 0.0_f64, String::new(), 0.0_f64);
        let mut whole = String::new();
        while word < last || said.len() < whole.len() {
            // the words come in the translator's steps of 0.48 s
            while word < last {
                let final_at = ((f64::from(word) / 2.7 + 1.7) / 0.48).ceil() * 0.48;
                if final_at > now {
                    break;
                }
                let w = format!(" {word}");
                whole += &w;
                q.add(Out::Earbuds, w, Lang::En, at(final_at), 0);
                word += 1;
            }
            let Some(u) = q.ready(at(now)).pop() else {
                now += 0.01;
                continue;
            };
            let first: f64 = u.text.split_whitespace().next().unwrap().parse().unwrap();
            furthest = furthest.max(now - first / 2.7);
            assert!((100..=FASTEST).contains(&u.speed));
            now += 0.16 + u.text.split_whitespace().count() as f64 * 0.43 * 100.0 / f64::from(u.speed);
            said += &u.text;
            q.done(u.id);
        }
        assert_eq!(said, whole);
        assert!(furthest < 7.0, "{furthest:.1} s");
    }
}

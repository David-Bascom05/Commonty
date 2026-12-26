//! Speaking the translations: the interface the phone's voice stands behind
//! (our own can take its place), and the queue of what is to be said.
//! Committed words only, in the pieces the engine gives, none twice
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
    pub lang: Lang,
    pub out: Out,
    /// how long after the first of its sound its first words were final
    pub after_ms: u64,
    /// and how long they then waited for what was being said
    pub waited_ms: u64,
}

/// The phone's side of speaking. `say` starts an utterance and returns at
/// once; how it goes comes back as `Translate::playing` and `Translate::said`.
/// It never says anything with a voice that needs the network, and never
/// plays on the speaker what was meant for earbuds
pub trait Voice: Send + Sync {
    /// Can this phone speak at all
    fn can(&self) -> bool;
    /// No voice for `lang` that works without the network
    fn missing(&self, lang: Lang) -> bool;
    fn earbuds(&self) -> bool;
    fn say(&self, utterance: &Utterance);
    /// Silent now, and what was being said is dropped
    fn hush(&self);
    /// The system's voice settings, to install one
    fn settings(&self);
}

/// A piece that has waited this long is not said any more: text goes on alone
pub const LATE: Duration = Duration::from_secs(8);

#[derive(Default)]
struct Waiting {
    pieces: VecDeque<(String, Lang, Instant, u64)>,
    /// the utterance being said there
    busy: Option<u64>,
}

#[derive(Default)]
pub struct Queue {
    // how much of each line's committed translation has been taken
    taken: HashMap<u64, usize>,
    outs: [Waiting; 2],
    next: u64,
    /// when the voice last gave up on what waited
    pub late: Option<Instant>,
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

    /// What to say now: for each output that is free, what waits in one
    /// language, together
    pub fn ready(&mut self, now: Instant) -> Vec<Utterance> {
        let mut ready = Vec::new();
        for out in OUTS {
            let w = &mut self.outs[out as usize];
            if w.pieces.front().is_some_and(|p| now.saturating_duration_since(p.2) > LATE) {
                drop_all(&mut w.pieces);
                self.late = Some(now);
            }
            if w.busy.is_some() {
                continue;
            }
            let Some((mut text, lang, since, after_ms)) = w.pieces.pop_front() else { continue };
            while w.pieces.front().is_some_and(|p| p.1 == lang) {
                let (mut more, ..) = w.pieces.pop_front().unwrap_or((String::new(), lang, now, 0));
                text.push_str(&more);
                more.zeroize();
            }
            self.next += 1;
            w.busy = Some(self.next);
            let waited_ms = now.saturating_duration_since(since).as_millis() as u64;
            ready.push(Utterance { id: self.next, text, lang, out, after_ms, waited_ms });
        }
        ready
    }

    /// Utterance `id` is over
    pub fn done(&mut self, id: u64) {
        for w in &mut self.outs {
            if w.busy == Some(id) {
                w.busy = None;
            }
        }
    }

    /// Nothing more is said on `out`
    pub fn hush(&mut self, out: Out) {
        let w = &mut self.outs[out as usize];
        drop_all(&mut w.pieces);
        w.busy = None;
    }

    /// A new talk, or none: nothing waits, and line numbers start over
    pub fn clear(&mut self) {
        OUTS.into_iter().for_each(|o| self.hush(o));
        self.taken.clear();
        self.late = None;
    }
}

fn drop_all(pieces: &mut VecDeque<(String, Lang, Instant, u64)>) {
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
    fn what_has_waited_too_long_is_dropped_and_said_so() {
        let (mut q, now) = (Queue::default(), Instant::now());
        q.add(Out::Speaker, "old".into(), Lang::En, now, 0);
        assert!(q.ready(now + LATE + Duration::from_secs(1)).is_empty());
        assert!(q.late.is_some());
    }
}

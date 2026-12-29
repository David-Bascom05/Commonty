//! What the voice does not say yet: a translation with a word that may be wrong
//! and would hurt (`careful`) waits until its sign has been on the screen for a
//! moment. Nothing overtakes it, and nothing is left out
use crate::careful::Doubt;
use commonty_translate::Lang;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// How long a sign is seen before the voice says the words
pub const SEEN: Duration = Duration::from_millis(500);

/// A line's committed translation as it stood, for the voice
pub struct Piece {
    pub line: u64,
    pub lang: Lang,
    pub solid: Zeroizing<String>,
    pub after_ms: u64,
    /// waiting since
    since: Instant,
    /// when it may be said; none yet: only once the sign is there
    due: Option<Instant>,
}

/// What is known of a line that is still spoken
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sure {
    Right,
    /// a word has no translation, which may only be slow
    Perhaps,
    /// something in it was not said
    Wrong,
}

#[derive(Default)]
pub struct Holding {
    pieces: VecDeque<Piece>,
    /// the line that has a sign, what it says and since when
    sign: Option<(u64, Vec<Doubt>, Instant)>,
}

impl Holding {
    /// Line `line` as it now stands, and what is on the screen about it. A sign
    /// is seen for a moment first; what may only be slow waits no longer than that
    pub fn take(&mut self, piece: (u64, Lang, &str, u64), sure: Sure, doubts: &[Doubt], now: Instant) {
        let (line, lang, solid, after_ms) = piece;
        let due = match sure {
            Sure::Right => Some(now),
            Sure::Wrong if doubts.is_empty() => None,
            _ if doubts.is_empty() => Some(self.pieces.back().filter(|p| p.line == line).map_or(now, |p| p.since) + SEEN),
            _ => Some(self.shown(line, doubts, now) + SEEN),
        };
        match self.pieces.back_mut().filter(|p| p.line == line) {
            Some(p) => {
                p.solid = solid.to_string().into();
                p.after_ms = p.after_ms.max(after_ms);
                p.due = due;
            }
            None => self.pieces.push_back(Piece { line, lang, solid: solid.to_string().into(), after_ms, since: now, due }),
        }
    }

    /// Line `line` is said to its end, and this is its sign, if it has one
    pub fn over(&mut self, line: u64, doubts: &[Doubt], now: Instant) {
        if let Some(at) = self.pieces.iter().position(|p| p.line == line) {
            self.pieces[at].due = Some(if doubts.is_empty() { now } else { self.shown(line, doubts, now) + SEEN });
        }
    }

    // since when all of this is on the screen
    fn shown(&mut self, line: u64, doubts: &[Doubt], now: Instant) -> Instant {
        match &self.sign {
            Some((of, shown, since)) if *of == line && doubts.iter().all(|d| shown.contains(d)) => *since,
            _ => {
                self.sign = Some((line, doubts.to_vec(), now));
                now
            }
        }
    }

    /// What may be said now, in the order it was heard
    pub fn ready(&mut self, now: Instant) -> Vec<Piece> {
        let n = self.pieces.iter().take_while(|p| p.due.is_some_and(|d| d <= now)).count();
        self.pieces.drain(..n).collect()
    }

    /// When the next of it may be said
    pub fn due(&self) -> Option<Instant> {
        self.pieces.front().and_then(|p| p.due)
    }

    /// Line `line` is not said any more: what waits of it
    pub fn drop_line(&mut self, line: u64) -> Option<Piece> {
        let at = self.pieces.iter().position(|p| p.line == line)?;
        self.pieces.remove(at)
    }

    /// Nothing waits any more
    pub fn clear(&mut self) {
        *self = Holding::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doubt(thing: &'static str) -> Doubt {
        Doubt { thing, said: thing.into(), meant: thing.into(), not: false, phrase: None }
    }

    fn said(h: &mut Holding, now: Instant) -> Vec<String> {
        h.ready(now).iter().map(|p| p.solid.to_string()).collect()
    }

    #[test]
    fn a_line_without_a_doubt_is_said_at_once() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((0, Lang::Zh, "你好", 900), Sure::Right, &[], now);
        assert_eq!(said(&mut h, now), ["你好"]);
        assert!(h.due().is_none());
    }

    #[test]
    fn a_doubted_one_waits_until_its_sign_was_seen_and_no_longer() {
        let (mut h, now) = (Holding::default(), Instant::now());
        // half made: it may still come
        h.take((0, Lang::Zh, "我对", 900), Sure::Perhaps, &[], now);
        assert!(said(&mut h, now + SEEN / 2).is_empty());
        let whole = now + Duration::from_millis(200);
        h.take((0, Lang::Zh, "我对苹果过敏", 0), Sure::Perhaps, &[doubt("peanuts")], whole);
        assert_eq!(h.due(), Some(whole + SEEN));
        // the next line does not overtake it
        h.take((1, Lang::Zh, "好的", 800), Sure::Right, &[], whole);
        assert!(said(&mut h, whole + SEEN / 2).is_empty());
        assert_eq!(said(&mut h, whole + SEEN), ["我对苹果过敏", "好的"]);
    }

    #[test]
    fn one_with_no_sign_yet_waits_for_the_next_words_or_the_end() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((0, Lang::Zh, "我们", 900), Sure::Perhaps, &[], now);
        assert!(said(&mut h, now + SEEN / 2).is_empty());
        h.over(0, &[], now + SEEN / 2);
        assert_eq!(said(&mut h, now + SEEN / 2), ["我们"]);
        // nor is it held for ever
        h.take((0, Lang::Zh, "我们两", 900), Sure::Perhaps, &[], now);
        h.take((0, Lang::Zh, "我们两个", 900), Sure::Perhaps, &[], now + SEEN / 2);
        assert_eq!(said(&mut h, now + SEEN), ["我们两个"]);
        h.take((1, Lang::Zh, "苹果", 900), Sure::Perhaps, &[], now);
        h.over(1, &[doubt("peanuts")], now);
        assert!(said(&mut h, now).is_empty());
        assert_eq!(said(&mut h, now + SEEN), ["苹果"]);
    }

    #[test]
    fn a_wrong_one_waits_for_its_sign_however_long() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((0, Lang::Zh, "九天", 900), Sure::Wrong, &[], now);
        assert!(said(&mut h, now + SEEN * 9).is_empty() && h.due().is_none());
        h.take((0, Lang::Zh, "九天后", 0), Sure::Wrong, &[doubt("number")], now + SEEN);
        assert_eq!(said(&mut h, now + SEEN * 2), ["九天后"]);
    }

    #[test]
    fn a_sign_already_seen_holds_nothing_more_and_a_new_one_does() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((0, Lang::En, "The apples", 900), Sure::Perhaps, &[doubt("peanuts")], now);
        assert_eq!(said(&mut h, now + SEEN).len(), 1);
        let later = now + SEEN * 3;
        h.take((0, Lang::En, "The apples and", 900), Sure::Perhaps, &[doubt("peanuts")], later);
        assert_eq!(said(&mut h, later), ["The apples and"]);
        h.take((0, Lang::En, "The apples and tea", 900), Sure::Perhaps, &[doubt("peanuts"), doubt("milk")], later);
        assert!(said(&mut h, later).is_empty());
        assert_eq!(said(&mut h, later + SEEN), ["The apples and tea"]);
    }

    #[test]
    fn what_comes_out_right_after_all_waits_no_longer() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((0, Lang::En, "At", 900), Sure::Perhaps, &[doubt("number")], now);
        h.take((0, Lang::En, "At 7:50", 900), Sure::Right, &[], now + SEEN / 5);
        assert_eq!(said(&mut h, now + SEEN / 5), ["At 7:50"]);
    }

    #[test]
    fn a_line_with_its_phrase_shown_instead_is_dropped() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((3, Lang::En, "Apples", 900), Sure::Perhaps, &[doubt("peanuts")], now);
        assert_eq!(h.drop_line(3).unwrap().solid.as_str(), "Apples");
        assert!(h.drop_line(3).is_none() && said(&mut h, now + SEEN).is_empty());
    }
}

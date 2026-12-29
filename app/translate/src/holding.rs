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
    /// when it may be said; none yet: the rest of the translation is still made
    due: Option<Instant>,
}

#[derive(Default)]
pub struct Holding {
    pieces: VecDeque<Piece>,
    /// the line that has a sign, what it says and since when
    sign: Option<(u64, Vec<Doubt>, Instant)>,
}

impl Holding {
    /// Line `line` as it now stands. `sure`: nothing in it is doubted. Else, of
    /// a `whole` translation, `doubts` are on the screen from `now`
    pub fn take(&mut self, piece: (u64, Lang, &str, u64), sure: bool, whole: bool, doubts: &[Doubt], now: Instant) {
        let (line, lang, solid, after_ms) = piece;
        let due = if sure {
            Some(now)
        } else if !whole {
            None
        } else {
            let since = match &self.sign {
                Some((of, shown, since)) if *of == line && doubts.iter().all(|d| shown.contains(d)) => *since,
                _ => {
                    self.sign = Some((line, doubts.to_vec(), now));
                    now
                }
            };
            Some(since + SEEN)
        };
        match self.pieces.back_mut().filter(|p| p.line == line) {
            Some(p) => {
                p.solid = solid.to_string().into();
                p.after_ms = p.after_ms.max(after_ms);
                p.due = due;
            }
            None => self.pieces.push_back(Piece { line, lang, solid: solid.to_string().into(), after_ms, due }),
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
        h.take((0, Lang::Zh, "你好", 900), true, false, &[], now);
        assert_eq!(said(&mut h, now), ["你好"]);
        assert!(h.due().is_none());
    }

    #[test]
    fn a_doubted_one_waits_until_its_sign_was_seen_and_no_longer() {
        let (mut h, now) = (Holding::default(), Instant::now());
        // half made: it may still come
        h.take((0, Lang::Zh, "我对", 900), false, false, &[], now);
        assert!(said(&mut h, now + SEEN * 9).is_empty() && h.due().is_none());
        let whole = now + Duration::from_millis(200);
        h.take((0, Lang::Zh, "我对苹果过敏", 0), false, true, &[doubt("peanuts")], whole);
        assert_eq!(h.due(), Some(whole + SEEN));
        // the next line does not overtake it
        h.take((1, Lang::Zh, "好的", 800), true, true, &[], whole);
        assert!(said(&mut h, whole + SEEN / 2).is_empty());
        assert_eq!(said(&mut h, whole + SEEN), ["我对苹果过敏", "好的"]);
    }

    #[test]
    fn a_sign_already_seen_holds_nothing_more_and_a_new_one_does() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((0, Lang::En, "The apples", 900), false, true, &[doubt("peanuts")], now);
        assert_eq!(said(&mut h, now + SEEN).len(), 1);
        let later = now + SEEN * 3;
        h.take((0, Lang::En, "The apples and", 900), false, true, &[doubt("peanuts")], later);
        assert_eq!(said(&mut h, later), ["The apples and"]);
        h.take((0, Lang::En, "The apples and tea", 900), false, true, &[doubt("peanuts"), doubt("milk")], later);
        assert!(said(&mut h, later).is_empty());
        assert_eq!(said(&mut h, later + SEEN), ["The apples and tea"]);
    }

    #[test]
    fn what_comes_out_right_after_all_waits_no_longer() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((0, Lang::En, "At", 900), false, true, &[doubt("number")], now);
        h.take((0, Lang::En, "At 7:50", 900), true, true, &[], now + SEEN / 5);
        assert_eq!(said(&mut h, now + SEEN / 5), ["At 7:50"]);
    }

    #[test]
    fn a_line_with_its_phrase_shown_instead_is_dropped() {
        let (mut h, now) = (Holding::default(), Instant::now());
        h.take((3, Lang::En, "Apples", 900), false, true, &[doubt("peanuts")], now);
        assert_eq!(h.drop_line(3).unwrap().solid.as_str(), "Apples");
        assert!(h.drop_line(3).is_none() && said(&mut h, now + SEEN).is_empty());
    }
}

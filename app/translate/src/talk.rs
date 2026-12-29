//! The conversation as the screen shows it, kept in memory only: built from
//! the engine's events, gone on Close or a lock
use crate::careful::{doubts, so_far, Doubt};
use crate::holding::Sure;
use commonty_translate::{Event, Lang, Tongue};
use serde::Serialize;
use std::time::Instant;
use zeroize::Zeroize;

/// Who spoke a line: told by its language
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Yours,
    Theirs,
}

/// One line of speech and its translation
#[derive(Clone, Debug, Default, Serialize)]
pub struct Line {
    pub line: u64,
    pub side: Option<Side>,
    pub heard: String,
    pub hearing: String,
    pub said: String,
    pub draft: String,
    /// `said` in the language of the one who typed it, to see what the other reads
    pub back: Option<String>,
    /// not spoken: typed during the talk, to be read as it stands
    pub typed: bool,
    /// words of it that may hurt if they are wrong, seen when it is over
    pub doubts: Vec<Doubt>,
    /// when it last changed (Talk::since)
    #[serde(skip)]
    pub rev: u64,
}

/// The most lines kept: hours of talk
pub const MOST: usize = 5000;

#[derive(Default)]
pub struct Talk {
    /// counts the conversations, so the screen knows to start over
    pub id: u64,
    pub rev: u64,
    pub lines: Vec<Line>,
    pub behind: bool,
    /// the place is so loud that much is misheard
    pub noisy: bool,
    /// some sound was not heard at all
    pub lost: bool,
    pub error: Option<String>,
    /// the battery was low, how far, and when that was seen: said once a talk
    pub low: Option<(u8, Instant)>,
    mine: Option<Lang>,
    /// a talk both type, for nobody listens for the other one's language: this
    pub with: Option<&'static Tongue>,
    /// the engine counts each sitting's lines from 0: here they go on
    base: u64,
    /// how many lines were typed, over every talk: no number comes twice
    told: u64,
    /// the file it was saved to, and the mark of the text in it
    pub saved: Option<(String, u64)>,
}

/// Typed lines are counted from here, beyond every spoken one
const TYPED: u64 = 1 << 40;

impl Talk {
    fn line(&mut self, number: u64) -> &mut Line {
        let at = match self.lines.iter().rposition(|l| l.line == number) {
            Some(i) => i,
            None => {
                if self.lines.len() >= MOST {
                    wipe(&mut self.lines.remove(0));
                }
                self.lines.push(Line { line: number, ..Line::default() });
                self.lines.len() - 1
            }
        };
        self.rev += 1;
        let line = &mut self.lines[at];
        line.rev = self.rev;
        line
    }

    /// Each event has the whole line as it now stands
    pub fn take(&mut self, event: Event) {
        match event {
            Event::Heard { line, lang, solid, open } => {
                let side = if Some(lang) == self.mine { Side::Yours } else { Side::Theirs };
                let l = self.line(self.base + line);
                l.side = Some(side);
                l.heard = solid;
                l.hearing = open;
            }
            Event::Translated { line, solid, open, whole, .. } => {
                let l = self.line(self.base + line);
                l.said = solid;
                l.draft = open;
                if whole {
                    let found = self.doubts_so_far(line).0;
                    let number = self.base + line;
                    if self.doubted(line) != found {
                        self.line(number).doubts = found;
                    }
                }
            }
            Event::Done { line } => self.doubt(self.base + line),
            Event::Behind { ms, lost_ms } => {
                self.behind = ms > 0;
                self.lost |= lost_ms > 0;
                self.rev += 1;
            }
            Event::Noisy { on } => {
                self.noisy = on;
                self.rev += 1;
            }
            Event::Failed { say, .. } => {
                self.error = Some(say);
                self.rev += 1;
            }
        }
    }

    /// A talk that both type, of a person whose language is `mine`, begins
    pub fn open(&mut self, mine: Lang, with: &'static Tongue) {
        self.clear(Some(mine));
        self.with = Some(with);
    }

    /// The other person's language
    pub fn theirs(&self) -> Option<&'static Tongue> {
        self.with.or_else(|| self.mine.map(|l| crate::other(l).into()))
    }

    /// A line one of them typed, for the other one to read, and its number
    pub fn tell(&mut self, side: Side, text: &str) -> u64 {
        self.told += 1;
        let number = TYPED + self.told;
        let l = self.line(number);
        (l.side, l.typed) = (Some(side), true);
        l.heard = text.into();
        number
    }

    /// Its translation as far as it is made; false when the line is gone
    pub fn telling(&mut self, number: u64, said: String, draft: String, back: Option<String>) -> bool {
        let there = self.lines.iter().any(|l| l.line == number);
        if there {
            let l = self.line(number);
            l.said.zeroize();
            l.draft.zeroize();
            l.back.zeroize();
            (l.said, l.draft, l.back) = (said, draft, back);
        }
        there
    }

    /// Looks for words in line `number` that may be wrong and would hurt
    pub fn doubt(&mut self, number: u64) {
        let (Some(mine), Some(theirs)) = (self.mine, self.theirs()) else { return };
        let Some(l) = self.lines.iter().find(|l| l.line == number) else { return };
        let mine = mine.into();
        let (from, to) = if l.side == Some(Side::Yours) { (mine, theirs) } else { (theirs, mine) };
        let found = doubts(from, &l.heard, to, &l.said);
        if l.doubts != found {
            self.line(number).doubts = found;
        }
    }

    // the same for a line still spoken, of all that is translated of it, also
    // what may change
    fn doubts_so_far(&self, line: u64) -> (Vec<Doubt>, Sure) {
        let number = self.base + line;
        let (Some(mine), Some(theirs)) = (self.mine, self.theirs()) else { return (Vec::new(), Sure::Right) };
        let Some(l) = self.lines.iter().find(|l| l.line == number) else { return (Vec::new(), Sure::Right) };
        let mine = mine.into();
        let (from, to) = if l.side == Some(Side::Yours) { (mine, theirs) } else { (theirs, mine) };
        let made = zeroize::Zeroizing::new(format!("{}{}", l.said, l.draft));
        so_far(from, &l.heard, to, &made, &l.said)
    }

    /// What is known of line `line` of this sitting, as far as it is made
    pub fn sure(&self, line: u64) -> Sure {
        self.doubts_so_far(line).1
    }

    /// The line of this sitting that `number` is
    pub fn heard_as(&self, number: u64) -> Option<u64> {
        number.checked_sub(self.base).filter(|_| number < TYPED)
    }

    /// The doubts shown on line `line` of this sitting
    pub fn doubted(&self, line: u64) -> &[Doubt] {
        self.lines.iter().find(|l| l.line == self.base + line).map_or(&[], |l| &l.doubts)
    }

    /// The person's own language, as the talk has it
    pub fn mine(&self) -> Option<Lang> {
        self.mine
    }

    /// The lines changed after `rev`
    pub fn since(&self, rev: u64) -> Vec<&Line> {
        self.lines.iter().filter(|l| l.rev > rev).collect()
    }

    /// Whether something is said that the saved file has not
    pub fn unsaved(&self) -> bool {
        !self.lines.is_empty() && self.saved.as_ref().is_none_or(|(_, text)| *text != mark(&self.text()))
    }

    /// The text as saved: who, what was said, and its translation
    pub fn text(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            let who = if l.side == Some(Side::Yours) { "You" } else { "Them" };
            out.push_str(&format!("{who}: {}{}\n", l.heard, l.hearing));
            if (!l.said.is_empty() || !l.draft.is_empty()) && l.said != l.heard {
                out.push_str(&format!("    {}{}\n", l.said, l.draft));
            }
        }
        out
    }

    /// Speech is heard again, of a person whose language is `mine`: under what
    /// was said before, unless that was another's
    pub fn go_on(&mut self, mine: Lang) {
        if self.lines.is_empty() || self.mine != Some(mine) {
            return self.clear(Some(mine));
        }
        let base = self.lines.iter().filter(|l| !l.typed).map(|l| l.line + 1).max().unwrap_or(self.base);
        *self = Talk { id: self.id + 1, rev: self.rev, lines: std::mem::take(&mut self.lines), mine: Some(mine), base, told: self.told, low: self.low, saved: self.saved.take(), ..Talk::default() };
    }

    /// Everything gone, the words wiped; the next talk, of a person whose
    /// language is `mine`
    pub fn clear(&mut self, mine: Option<Lang>) {
        self.lines.iter_mut().for_each(wipe);
        *self = Talk { id: self.id + 1, mine, told: self.told, ..Talk::default() };
    }
}

/// Tells one text from another; kept in the talk alone, and gone with it
pub fn mark(text: &str) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(text)
}

fn wipe(l: &mut Line) {
    for s in [&mut l.heard, &mut l.hearing, &mut l.said, &mut l.draft] {
        s.zeroize();
    }
    l.back.zeroize();
    for d in &mut l.doubts {
        d.said.zeroize();
        d.meant.zeroize();
    }
    l.doubts.clear();
}

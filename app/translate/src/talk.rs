//! The conversation as the screen shows it, kept in memory only: built from
//! the engine's events, gone on Close or a lock
use commonty_translate::{Event, Lang};
use serde::Serialize;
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
    /// some sound was not heard at all
    pub lost: bool,
    pub error: Option<String>,
    mine: Option<Lang>,
    /// the engine counts each sitting's lines from 0: here they go on
    base: u64,
}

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
            Event::Translated { line, solid, open, .. } => {
                let l = self.line(self.base + line);
                l.said = solid;
                l.draft = open;
            }
            Event::Done { .. } => {}
            Event::Behind { ms, lost_ms } => {
                self.behind = ms > 0;
                self.lost |= lost_ms > 0;
                self.rev += 1;
            }
            Event::Failed { say, .. } => {
                self.error = Some(say);
                self.rev += 1;
            }
        }
    }

    /// The lines changed after `rev`
    pub fn since(&self, rev: u64) -> Vec<&Line> {
        self.lines.iter().filter(|l| l.rev > rev).collect()
    }

    /// The text as saved: who, what was said, and its translation
    pub fn text(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            let who = if l.side == Some(Side::Yours) { "You" } else { "Them" };
            out.push_str(&format!("{who}: {}{}\n", l.heard, l.hearing));
            if !l.said.is_empty() || !l.draft.is_empty() {
                out.push_str(&format!("    {}{}\n", l.said, l.draft));
            }
        }
        out
    }

    /// Speech is heard again, of a person whose language is `mine`: under what
    /// was said before, unless that was another's
    pub fn go_on(&mut self, mine: Lang) {
        let Some(last) = self.lines.iter().map(|l| l.line).max().filter(|_| self.mine == Some(mine)) else {
            return self.clear(Some(mine));
        };
        *self = Talk { id: self.id + 1, rev: self.rev, lines: std::mem::take(&mut self.lines), mine: Some(mine), base: last + 1, ..Talk::default() };
    }

    /// Everything gone, the words wiped; the next talk, of a person whose
    /// language is `mine`
    pub fn clear(&mut self, mine: Option<Lang>) {
        self.lines.iter_mut().for_each(wipe);
        *self = Talk { id: self.id + 1, mine, ..Talk::default() };
    }
}

fn wipe(l: &mut Line) {
    for s in [&mut l.heard, &mut l.hearing, &mut l.said, &mut l.draft] {
        s.zeroize();
    }
}

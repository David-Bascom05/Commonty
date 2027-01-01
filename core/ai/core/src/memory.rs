//! What a person asked to have remembered (docs/design/ai.md, Memory): lines
//! of their own, a record each in `ai/memory/`, so that one deleted is gone
//! with every version of it. A line goes nowhere before the person has seen
//! it beside a question (`shown`).
use crate::chat::id_ok;
use serde::{Deserialize, Serialize};

pub const FOLDER: &str = "ai/memory/";
/// Characters of a line, and lines
pub const MOST_LINE: usize = 300;
pub const MOST_LINES: usize = 40;
/// Characters of lines a model on the person's own hardware is given, which reads slowly: the newest
pub const HERE: usize = 2000;

pub fn path(id: &str) -> Option<String> {
    id_ok(id).then(|| format!("{FOLDER}{id}"))
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// when it was first kept
    pub made: u64,
    pub at: u64,
    /// the person has seen it where it would go with a question
    #[serde(default)]
    pub shown: bool,
}

impl Line {
    pub fn parse(bytes: &[u8]) -> Option<Line> {
        serde_json::from_slice(bytes).ok()
    }
    /// Of two devices' the newer words, seen if they were seen on either
    pub fn merge(a: Line, b: Line) -> Line {
        let shown = if a.text == b.text { a.shown || b.shown } else { false };
        let new = if b.at > a.at { b } else { a };
        Line { shown: new.shown || shown, ..new }
    }
}

/// The first lines of `all` (the newest first) that go to a model here
pub fn fits(all: &[Line]) -> usize {
    let mut used = 0;
    all.iter().take_while(|l| { used += l.text.chars().count(); used <= HERE }).count()
}

/// As a model is told of them; nothing without any
pub fn framed(lines: &[String]) -> Option<String> {
    (!lines.is_empty()).then(|| {
        let all: String = lines.iter().map(|l| format!("- {l}\n")).collect();
        format!("What the person asked you to remember about them. Use a line only where it helps the answer, and do not bring them up yourself:\n{}", all.trim_end())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_changed_elsewhere_is_not_seen_by_that() {
        let l = |text: &str, at, shown| Line { text: text.into(), made: 1, at, shown };
        assert!(Line::merge(l("a", 1, true), l("a", 2, false)).shown);
        assert_eq!(Line::merge(l("a", 1, true), l("b", 2, false)), l("b", 2, false));
        assert_eq!(Line::merge(l("b", 2, true), l("a", 1, false)), l("b", 2, true));
    }

    #[test]
    fn a_model_here_is_given_the_newest_that_fit() {
        let l = Line { text: "x".repeat(300), ..Default::default() };
        assert_eq!((fits(&vec![l; 40]), fits(&[])), (6, 0));
    }
}

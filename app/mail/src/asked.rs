//! What a person typed into Mail's search: words, each of which a message has
//! to say somewhere, in any order; "a phrase" in quotes stays together; and the
//! signs other mail programs have, `from:`, `to:`, `subject:`, `label:`,
//! `has:attachment`, `is:unread`, `is:read` and `is:starred`; and `after:` and `before:` a
//! day, which the page has made a moment, as only it knows the person's zone
use commonty_app_core::message;
use commonty_mail::index::Entry;

/// The most words one search looks for, a bit each (texts.rs)
const MOST: usize = 32;

/// All in small letters
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Asked {
    /// said in the subject, by the sender's name or address (the recipient's, of sent mail), or in the text
    pub words: Vec<String>,
    from: Vec<String>,
    to: Vec<String>,
    subject: Vec<String>,
    label: Vec<String>,
    attachment: bool,
    read: Option<bool>,
    starred: bool,
    /// received from this moment on, and before that one
    after: Option<u64>,
    before: Option<u64>,
}

impl Asked {
    pub fn of(text: &str) -> Asked {
        let mut a = Asked::default();
        for word in split(&text.to_lowercase()) {
            let (sign, of) = match word.split_once(':') {
                Some((sign, of)) if !word.starts_with('"') => (sign, of.trim_matches('"')),
                _ => ("", word.trim_matches('"')),
            };
            match (sign, of) {
                // still being typed
                ("from" | "to" | "subject" | "label" | "has" | "is" | "after" | "before" | "", "") => {}
                ("from", of) => a.from.push(of.into()),
                ("to", of) => a.to.push(of.into()),
                ("subject", of) => a.subject.push(of.into()),
                ("label", of) => a.label.push(of.into()),
                ("has", "attachment" | "attachments") => a.attachment = true,
                ("is", "unread") => a.read = Some(false),
                ("is", "read") => a.read = Some(true),
                ("is", "starred") => a.starred = true,
                ("after" | "before", of) if of.chars().all(|c| c.is_ascii_digit() || "-/.".contains(c)) => {
                    let at = if sign == "after" { &mut a.after } else { &mut a.before };
                    // (half a date is still being typed)
                    *at = of.parse().ok().filter(|_| of.len() > 4).or(*at);
                }
                ("", of) => a.words.push(of.into()),
                // no sign: a time, a web address, "re:"
                _ => a.words.push(word.replace('"', "")),
            }
        }
        a.words.sort();
        a.words.dedup();
        a.words.truncate(MOST);
        a
    }

    /// The words this message does not say in what the list knows of it, a
    /// bit each: its text has to. None: it is not one that is asked for
    pub fn left(&self, e: &Entry) -> Option<u32> {
        let has = |of: &[&str], all: &[String]| all.iter().all(|w| of.iter().any(|o| o.to_lowercase().contains(w)));
        let subject = message::decode_header(&e.subject).to_lowercase();
        let asked = has(&[&e.from, &e.from_address], &self.from)
            && has(&[&e.to], &self.to)
            && has(&[&subject], &self.subject)
            && self.label.iter().all(|w| e.labels.iter().any(|l| l.to_lowercase() == *w))
            && (!self.attachment || e.attachments > 0)
            && self.read.is_none_or(|r| e.read == r)
            && (!self.starred || e.starred())
            && self.after.is_none_or(|at| e.received >= at)
            && self.before.is_none_or(|at| e.received < at);
        asked.then(|| {
            // of sent mail, whom it went to
            let to = if e.sent { e.to.as_str() } else { "" };
            let people = [&e.from, &e.from_address, to].map(str::to_lowercase);
            self.bits(|w| !subject.contains(w) && !people.iter().any(|p| p.contains(w)))
        })
    }

    /// Those of the words that `is` holds for
    pub fn bits(&self, is: impl Fn(&str) -> bool) -> u32 {
        self.words.iter().enumerate().filter(|(_, w)| is(w)).fold(0, |all, (i, _)| all | 1 << i)
    }
}

// at white space, but not inside quotes
fn split(text: &str) -> Vec<String> {
    let (mut all, mut quoted) = (vec![String::new()], false);
    for c in text.chars() {
        if c == '"' {
            quoted = !quoted;
        }
        if c.is_whitespace() && !quoted { all.push(String::new()) } else if let Some(w) = all.last_mut() { w.push(c) }
    }
    all.retain(|w| !w.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_words_phrases_and_signs() {
        let w = |t: &str| Asked::of(t).words;
        assert_eq!(w("Friday  maria"), ["friday", "maria"]);
        assert_eq!(w("\"Maria and\" Bob"), ["bob", "maria and"]);
        assert_eq!(w("at 10:30 re: https://a.example"), ["10:30", "at", "https://a.example", "re:"]);
        // half a phrase, half a sign: what is there so far
        assert_eq!((w("\"maria and"), w("from: x"), w("\"")), (vec!["maria and".to_string()], vec!["x".to_string()], vec![]));
        let a = Asked::of("from:\"Maria Alvarez\" subject:Books label:shops has:attachment is:unread to:me x");
        assert_eq!((a.from, a.subject, a.label, a.attachment, a.read, a.to, a.words), (vec!["maria alvarez".into()], vec!["books".into()], vec!["shops".into()], true, Some(false), vec!["me".into()], vec!["x".into()]));
        assert_eq!(Asked::of(&(0..99).map(|i| format!("w{i} ")).collect::<String>()).words.len(), MOST);
    }

    #[test]
    fn only_words_the_list_does_not_say_are_left_for_the_text() {
        let e: Entry = serde_json::from_value(serde_json::json!({ "id": "1", "received": 1, "from": "maria", "to": "ann", "subject": "Books due", "date": "", "size": 1,
            "checks": commonty_mail::summary::Checks::default(), "member": true, "labels": ["shops"], "attachments": 1 })).unwrap();
        let left = |t: &str| Asked::of(t).left(&e).map(u32::count_ones);
        assert_eq!((left("due maria"), left("maria friday"), left("Mari label:Shops is:unread has:attachment")), (Some(0), Some(1), Some(0)));
        let at = |received: u64, t: &str| Asked::of(t).left(&Entry { received, ..e.clone() }).is_some();
        assert!(at(100_000, "after:100000 before:100001") && !at(99_999, "after:100000") && !at(100_001, "before:100001"));
        // half a date, and what is none
        assert!(at(1, "after:2026 before:2026-0") && Asked::of("before:noon").words == ["before:noon"]);
        let star = Entry { labels: vec![commonty_mail::index::STARRED.into()], ..e.clone() };
        assert!(Asked::of("is:starred").left(&star).is_some());
        for not in ["from:bob", "subject:friday", "label:shop", "is:read", "is:starred"] {
            assert_eq!(left(not), None, "{not}");
        }
    }
}

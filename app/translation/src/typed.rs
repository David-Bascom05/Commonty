//! Text the person typed or pasted, and its translation: kept in memory only,
//! a piece at a time, so that a change translates again only what it changed
use crate::other;
use commonty_translate::{detect, guess, pieces, Lang, Tongue};
use zeroize::Zeroize;

/// The most characters taken at once
pub const MOST: usize = 5000;

struct Part {
    /// the white space before it, as typed
    gap: String,
    text: String,
    made: Option<String>,
}

/// One piece to translate
pub(crate) struct Next {
    /// the text it is of: `Typed::made` drops what came too late
    pub of: u64,
    pub at: usize,
    pub text: String,
    pub to: &'static Tongue,
    /// the language the person says it is in
    pub from: Option<&'static Tongue>,
}

impl Drop for Next {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

#[derive(Default)]
pub struct Typed {
    /// moved on by every change of the text
    of: u64,
    text: String,
    to: Option<&'static Tongue>,
    from: Option<&'static Tongue>,
    parts: Vec<Part>,
    /// the piece in work, as far as it is made
    draft: String,
    /// somebody is translating, and will see every change
    pub working: bool,
    pub error: Option<String>,
    /// wiped with a piece in work: that one is not to be finished
    stop: bool,
}

impl Typed {
    /// The text as it now stands, wanted in `into`: one that is in it already
    /// is wanted in the person's own, `yours`; with none picked, English and
    /// Chinese each go into the other. Whether somebody has to begin translating
    pub fn set(&mut self, text: &str, into: Option<&'static Tongue>, yours: Lang) -> bool {
        let to = match into {
            None => other(detect(text)).into(),
            Some(t) if !t.has(text) => t,
            Some(t) if *t == *<&Tongue>::from(yours) => other(yours).into(),
            Some(_) => yours.into(),
        };
        self.ask(text, to, None)
    }

    /// The text wanted in `to`, and nothing else for it. `from`: the person
    /// says what language it is in, so none of it passes for one in `to`
    /// already. Whether somebody has to begin translating
    pub fn ask(&mut self, text: &str, to: &'static Tongue, from: Option<&'static Tongue>) -> bool {
        if text == self.text && self.to == Some(to) && self.from == from && self.error.is_none() {
            return false;
        }
        let mut old = std::mem::take(&mut self.parts);
        if self.to != Some(to) || self.from != from {
            old.iter_mut().for_each(wipe);
            old.clear();
            self.draft.zeroize();
        }
        self.parts = pieces(text)
            .into_iter()
            .map(|(gap, text)| {
                let made = old.iter().find(|p| p.text == text).and_then(|p| p.made.clone());
                Part { gap: gap.into(), text: text.into(), made }
            })
            .collect();
        // a changed piece's old translation is shown until the new one comes
        if let Some(at) = self.parts.iter().position(|p| p.made.is_none()) {
            if let Some(before) = old.get(at).and_then(|p| p.made.clone()) {
                self.draft.zeroize();
                self.draft = before;
            }
        }
        old.iter_mut().for_each(wipe);
        self.text.zeroize();
        self.text = text.into();
        self.to = Some(to);
        self.from = from;
        self.error = None;
        self.of += 1;
        !std::mem::replace(&mut self.working, true)
    }

    /// The next piece, or none: then nobody is working any more
    pub(crate) fn next(&mut self) -> Option<Next> {
        self.stop = false;
        let Some(to) = self.to else {
            self.working = false;
            return None;
        };
        // what has no word stays as it is, and what is in that language already:
        // among Chinese going into English, so is a name in Latin letters, but
        // no line of a third language
        let chinese = to.code == "en" && detect(&self.text) == Lang::Zh;
        let told = self.from.is_some();
        let stays = |p: &Part| !p.text.contains(char::is_alphabetic) || (!told && (to.has(&p.text) || (chinese && detect(&p.text) == Lang::En && guess(&p.text).is_none_or(|t| t.code == "en"))));
        for p in self.parts.iter_mut().filter(|p| p.made.is_none() && stays(p)) {
            p.made = Some(p.text.clone());
        }
        let at = self.parts.iter().position(|p| p.made.is_none()).filter(|_| self.error.is_none());
        let Some(at) = at else {
            self.draft.zeroize();
            self.working = false;
            return None;
        };
        Some(Next { of: self.of, at, text: self.parts[at].text.clone(), to, from: self.from })
    }

    /// The piece in work so far; whether the rest of it is wanted
    pub fn drafted(&mut self, of: u64, made: &str) -> bool {
        if of == self.of && !made.is_empty() {
            self.draft.zeroize();
            self.draft = made.into();
        }
        !self.stop
    }

    pub(crate) fn made(&mut self, next: &Next, made: String) {
        if next.of == self.of {
            self.draft.zeroize();
            self.parts[next.at].made = Some(made);
        }
    }

    pub fn failed(&mut self, of: u64, why: String) {
        if of == self.of {
            self.error = Some(why);
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text it is now: what `failed` is told of
    pub fn of(&self) -> u64 {
        self.of
    }

    /// The language the person said it is in
    pub fn from(&self) -> Option<&'static Tongue> {
        self.from
    }

    /// The language it is translated into
    pub fn to(&self) -> Option<&'static Tongue> {
        self.to
    }

    /// The translation: what is made, and what may still change
    pub fn said(&self) -> (String, String) {
        let mut out = String::new();
        for p in &self.parts {
            // lines stay lines; between sentences, what the language written has
            if p.gap.contains('\n') {
                out += &p.gap;
            } else if !out.is_empty() && self.to.is_some_and(|t| t.spaced) {
                out.push(' ');
            }
            match &p.made {
                Some(made) => out += made,
                None => return (out, self.draft.clone()),
            }
        }
        (out, String::new())
    }

    /// The translation a line at a time, as many as the text has: empty where
    /// there is none yet. What a model wrote in several lines is one
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![String::new()];
        for p in &self.parts {
            for _ in p.gap.matches('\n') {
                out.push(String::new());
            }
            let Some(line) = out.last_mut() else { break };
            if !line.is_empty() && self.to.is_some_and(|t| t.spaced) {
                line.push(' ');
            }
            let made = p.made.as_deref().unwrap_or(&self.draft);
            line.push_str(&made.split_whitespace().collect::<Vec<_>>().join(" "));
            if p.made.is_none() {
                break;
            }
        }
        out.resize(self.text.matches('\n').count() + 1, String::new());
        out
    }

    /// Every word wiped. Whoever is translating stops where they are
    pub fn clear(&mut self) {
        self.parts.iter_mut().for_each(wipe);
        self.text.zeroize();
        self.draft.zeroize();
        *self = Typed { of: self.of + 1, working: self.working, stop: self.working, ..Typed::default() };
    }
}

fn wipe(p: &mut Part) {
    p.gap.zeroize();
    p.text.zeroize();
    p.made.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;

    // what is asked for, each answered with itself in brackets
    fn work(t: &mut Typed) -> Vec<String> {
        let mut asked = Vec::new();
        while let Some(n) = t.next() {
            asked.push(n.text.clone());
            t.made(&n, format!("[{}]", n.text));
        }
        asked
    }

    #[test]
    fn a_change_translates_again_only_what_it_changed() {
        let mut t = Typed::default();
        assert!(t.set("One line.\nTwo lines.", None, Lang::En));
        assert_eq!(work(&mut t), ["One line.", "Two lines."]);
        assert!(t.set("One line.\nTwo long lines.\n\nThree.", None, Lang::En));
        assert_eq!(t.said(), ("[One line.]\n".into(), "[Two lines.]".into()));
        assert_eq!(work(&mut t), ["Two long lines.", "Three."]);
        assert_eq!(t.said().0, "[One line.]\n[Two long lines.]\n\n[Three.]");
        assert!(!t.set("One line.\nTwo long lines.\n\nThree.", None, Lang::En), "nothing new");
    }

    #[test]
    fn what_is_in_the_other_language_already_stays() {
        let mut t = Typed::default();
        t.set("Call us.\n555-0134 🙂", None, Lang::En);
        assert_eq!(work(&mut t), ["Call us."]);
        assert_eq!(t.said().0, "[Call us.]\n555-0134 🙂");
        t.set("请在这里等我们一下。\nCommonty\n谢谢你们。", None, Lang::En);
        assert_eq!(work(&mut t), ["请在这里等我们一下。", "谢谢你们。"]);
        assert_eq!(t.said().0, "[请在这里等我们一下。]\nCommonty\n[谢谢你们。]");
        assert_eq!(t.to(), Some(Lang::En.into()));
        // a picture's text may hold several languages
        t.ask("今天晚上一起吃饭吗？\nCommonty\nLa réunion est reportée à lundi prochain.", Tongue::of("en").unwrap(), None);
        assert_eq!(work(&mut t), ["今天晚上一起吃饭吗？", "La réunion est reportée à lundi prochain."]);
    }

    #[test]
    fn an_answer_that_comes_too_late_is_dropped() {
        let mut t = Typed::default();
        t.set("Good morning.", None, Lang::En);
        let late = t.next().unwrap();
        assert!(!t.set("Good evening.", None, Lang::En), "whoever works sees it");
        assert!(t.drafted(late.of, "no"));
        t.made(&late, "no".into());
        t.failed(late.of, "no".into());
        assert_eq!((t.said(), t.error.clone()), ((String::new(), String::new()), None));
        assert_eq!(work(&mut t), ["Good evening."]);
        let late = { t.set("Good night.", None, Lang::En); t.next().unwrap() };
        t.clear();
        assert!(!t.drafted(late.of, "no"), "the piece in work is not finished");
        t.set("Good day.", None, Lang::En);
        assert!(!t.drafted(late.of, "no") && t.next().is_some() && t.drafted(late.of, "no"));
        t.clear();
        t.made(&late, "no".into());
        assert!(t.next().is_none() && !t.working && t.text().is_empty() && t.said().0.is_empty());
    }

    #[test]
    fn as_many_lines_come_out_as_went_in() {
        let mut t = Typed::default();
        t.ask("Exit\n\nPlatform 2. Mind the gap.\n", Tongue::of("es").unwrap(), None);
        assert_eq!(t.lines(), ["", "", "", ""]);
        let n = t.next().unwrap();
        assert!(t.drafted(n.of, "Sal"));
        assert_eq!(t.lines(), ["Sal", "", "", ""]);
        // a model that writes two lines for one moves none of those after it
        t.made(&n, "Salida\nde aquí".into());
        work(&mut t);
        assert_eq!(t.lines(), ["Salida de aquí", "", "[Platform 2. Mind the gap.]", ""]);
    }

    #[test]
    fn a_language_the_person_corrects_is_translated_even_from_what_looks_like_the_other() {
        let mut t = Typed::default();
        let en = Tongue::of("en").unwrap();
        t.ask("Are you there", en, None);
        assert!(work(&mut t).is_empty());
        t.ask("Are you there", en, Tongue::of("nl"));
        assert_eq!(t.next().unwrap().from, Tongue::of("nl"));
        assert_eq!(work(&mut t), ["Are you there"]);
    }

    #[test]
    fn another_language_translates_all_of_it_again() {
        let mut t = Typed::default();
        let (en, es) = (Tongue::of("en"), Tongue::of("es"));
        let mut into = |text: &str, into, yours| {
            t.set(text, into, yours);
            (work(&mut t).len(), t.to())
        };
        assert_eq!(into("Where is the station?", es, Lang::En), (1, es));
        assert_eq!(into("Where is the station?", es, Lang::En), (0, es));
        // it is English already: into the other one's, or the person's own
        assert_eq!(into("Where is the station?", en, Lang::En), (1, Tongue::of("zh")));
        assert_eq!(into("车站在哪儿？", Tongue::of("zh"), Lang::En), (1, en));
        assert_eq!(into("¿Dónde está la estación?", en, Lang::En), (1, en));
    }
}

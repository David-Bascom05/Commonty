//! Text the person typed or pasted, and its translation: kept in memory only,
//! a piece at a time, so that a change translates again only what it changed
use crate::careful::{doubts, Doubt};
use crate::other;
use commonty_translate::{detect, pieces, Lang, Tongue};
use zeroize::Zeroize;

/// The most characters taken at once
pub const MOST: usize = 5000;

/// A text of so many characters or fewer is translated back for the one who
/// typed it: a few sentences for somebody to read, where a wrong word matters
const BACK: usize = 500;

struct Part {
    /// the white space before it, as typed
    gap: String,
    text: String,
    made: Option<String>,
    /// `made` in the language of the one who typed it
    back: Option<String>,
}

/// One piece to translate
pub struct Next {
    /// the text it is of: `Typed::made` drops what came too late
    pub of: u64,
    pub at: usize,
    pub text: String,
    pub to: &'static Tongue,
    /// a translation, to be put back into the person's own language
    pub back: bool,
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
    /// the language it was typed in, where that is known
    from: Option<&'static Tongue>,
    /// what the other person writes in, as last said
    theirs: Option<&'static Tongue>,
    /// the person's own language, when what they typed is put back into it
    own: Option<&'static Tongue>,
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
    /// Chinese each go into the other. `theirs`: what the other person writes in.
    /// Whether somebody has to begin translating
    pub fn set(&mut self, text: &str, into: Option<&'static Tongue>, theirs: Option<&'static Tongue>, yours: Lang) -> bool {
        let to = match into {
            None => other(detect(text)).into(),
            Some(t) if !t.has(text) => t,
            Some(t) if *t == *<&Tongue>::from(yours) => other(yours).into(),
            Some(_) => yours.into(),
        };
        self.theirs = theirs.or(self.theirs);
        let own: &'static Tongue = yours.into();
        self.from = match into {
            Some(t) if t.has(text) => Some(t),
            _ if to != own => Some(if detect(text) == Lang::Zh { Lang::Zh.into() } else { own }),
            _ => self.theirs.or_else(|| Some(<&Tongue>::from(other(yours))).filter(|t| t.has(text))),
        };
        if text == self.text && self.to == Some(to) && self.error.is_none() {
            return false;
        }
        let mut old = std::mem::take(&mut self.parts);
        if self.to != Some(to) {
            old.iter_mut().for_each(wipe);
            old.clear();
            self.draft.zeroize();
        }
        self.parts = pieces(text)
            .into_iter()
            .map(|(gap, text)| {
                let had = old.iter().find(|p| p.text == text);
                let (made, back) = (had.and_then(|p| p.made.clone()), had.and_then(|p| p.back.clone()));
                Part { gap: gap.into(), text: text.into(), made, back }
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
        self.own = Some(yours.into()).filter(|own| *own != to && text.chars().count() <= BACK);
        self.error = None;
        self.of += 1;
        !std::mem::replace(&mut self.working, true)
    }

    /// The next piece, or none: then nobody is working any more
    pub fn next(&mut self) -> Option<Next> {
        self.stop = false;
        let Some(to) = self.to else {
            self.working = false;
            return None;
        };
        // what has no word stays as it is, and what is in that language already:
        // among Chinese going into English, so is a name in Latin letters
        let chinese = to.code == "en" && detect(&self.text) == Lang::Zh;
        let stays = |p: &Part| !p.text.contains(char::is_alphabetic) || to.has(&p.text) || (chinese && detect(&p.text) == Lang::En);
        for p in self.parts.iter_mut().filter(|p| p.made.is_none() && stays(p)) {
            p.made = Some(p.text.clone());
            p.back = Some(p.text.clone());
        }
        let at = self.parts.iter().position(|p| p.made.is_none()).filter(|_| self.error.is_none());
        let Some(at) = at else {
            self.draft.zeroize();
            // all of it is there to read: now back, for the one who typed it
            let back = self.own.filter(|_| self.error.is_none()).and_then(|own| Some((own, self.parts.iter().position(|p| p.back.is_none())?)));
            let Some((to, at)) = back else {
                self.working = false;
                return None;
            };
            return Some(Next { of: self.of, at, text: self.parts[at].made.clone().unwrap_or_default(), to, back: true });
        };
        Some(Next { of: self.of, at, text: self.parts[at].text.clone(), to, back: false })
    }

    /// The piece in work so far; whether the rest of it is wanted
    pub fn drafted(&mut self, next: &Next, made: &str) -> bool {
        if !next.back && next.of == self.of && !made.is_empty() {
            self.draft.zeroize();
            self.draft = made.into();
        }
        !self.stop
    }

    /// Whether the text is still the one `next` is of
    pub fn stands(&self, next: &Next) -> bool {
        next.of == self.of
    }

    pub fn made(&mut self, next: &Next, made: String) {
        if next.of != self.of {
            return;
        }
        if next.back {
            self.parts[next.at].back = Some(made);
            return;
        }
        self.draft.zeroize();
        self.parts[next.at].made = Some(made);
    }

    pub fn failed(&mut self, next: &Next, why: String) {
        if next.of != self.of {
            return;
        }
        if next.back {
            // the translation stands without it
            self.own = None;
        } else {
            self.error = Some(why);
        }
    }

    /// Whether some of the translation is still to come
    pub fn translating(&self) -> bool {
        self.working && (self.parts.is_empty() || self.error.is_none() && self.parts.iter().any(|p| p.made.is_none()))
    }

    /// The translation in the person's own language again, once all of it is
    /// there: how they see a wrong word in a language they don't read
    pub fn back(&self) -> Option<String> {
        let own = self.own.filter(|_| !self.parts.is_empty())?;
        let mut out = String::new();
        for p in &self.parts {
            if p.gap.contains('\n') {
                out += &p.gap;
            } else if !out.is_empty() && own.spaced {
                out.push(' ');
            }
            out += p.back.as_ref()?;
        }
        Some(out)
    }

    /// What in the translation, as far as it is made, may hurt if it is wrong
    pub fn doubts(&self) -> Vec<Doubt> {
        let (Some(from), Some(to)) = (self.from, self.to) else { return Vec::new() };
        let mut out: Vec<Doubt> = Vec::new();
        for p in &self.parts {
            for d in doubts(from, &p.text, to, p.made.as_deref().unwrap_or_default()) {
                if !out.contains(&d) {
                    out.push(d);
                }
            }
        }
        out
    }

    pub fn text(&self) -> &str {
        &self.text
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
    p.back.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;

    // what is asked for, each answered with itself in brackets
    fn work(t: &mut Typed) -> Vec<String> {
        let mut asked = Vec::new();
        while let Some(n) = t.next() {
            if !n.back {
                asked.push(n.text.clone());
            }
            t.made(&n, format!("[{}]", n.text));
        }
        asked
    }

    #[test]
    fn a_change_translates_again_only_what_it_changed() {
        let mut t = Typed::default();
        assert!(t.set("One line.\nTwo lines.", None, None, Lang::En));
        assert_eq!(work(&mut t), ["One line.", "Two lines."]);
        assert!(t.set("One line.\nTwo long lines.\n\nThree.", None, None, Lang::En));
        assert_eq!(t.said(), ("[One line.]\n".into(), "[Two lines.]".into()));
        assert_eq!(work(&mut t), ["Two long lines.", "Three."]);
        assert_eq!(t.said().0, "[One line.]\n[Two long lines.]\n\n[Three.]");
        assert!(!t.set("One line.\nTwo long lines.\n\nThree.", None, None, Lang::En), "nothing new");
    }

    #[test]
    fn what_is_in_the_other_language_already_stays() {
        let mut t = Typed::default();
        t.set("Call us.\n555-0134 🙂", None, None, Lang::En);
        assert_eq!(work(&mut t), ["Call us."]);
        assert_eq!(t.said().0, "[Call us.]\n555-0134 🙂");
        t.set("请在这里等我们一下。\nCommonty\n谢谢你们。", None, None, Lang::En);
        assert_eq!(work(&mut t), ["请在这里等我们一下。", "谢谢你们。"]);
        assert_eq!(t.said().0, "[请在这里等我们一下。]\nCommonty\n[谢谢你们。]");
        assert_eq!(t.to(), Some(Lang::En.into()));
    }

    #[test]
    fn an_answer_that_comes_too_late_is_dropped() {
        let mut t = Typed::default();
        t.set("Good morning.", None, None, Lang::En);
        let late = t.next().unwrap();
        assert!(!t.set("Good evening.", None, None, Lang::En), "whoever works sees it");
        assert!(t.drafted(&late, "no"));
        t.made(&late, "no".into());
        t.failed(&late, "no".into());
        assert_eq!((t.said(), t.error.clone()), ((String::new(), String::new()), None));
        assert_eq!(work(&mut t), ["Good evening."]);
        let late = { t.set("Good night.", None, None, Lang::En); t.next().unwrap() };
        t.clear();
        assert!(!t.drafted(&late, "no"), "the piece in work is not finished");
        t.set("Good day.", None, None, Lang::En);
        assert!(!t.drafted(&late, "no") && t.next().is_some() && t.drafted(&late, "no"));
        t.clear();
        t.made(&late, "no".into());
        assert!(t.next().is_none() && !t.working && t.text().is_empty() && t.said().0.is_empty());
    }

    #[test]
    fn another_language_translates_all_of_it_again() {
        let mut t = Typed::default();
        let (en, es) = (Tongue::of("en"), Tongue::of("es"));
        let mut into = |text: &str, into, yours| {
            t.set(text, into, None, yours);
            (work(&mut t).len(), t.to())
        };
        assert_eq!(into("Where is the station?", es, Lang::En), (1, es));
        assert_eq!(into("Where is the station?", es, Lang::En), (0, es));
        // it is English already: into the other one's, or the person's own
        assert_eq!(into("Where is the station?", en, Lang::En), (1, Tongue::of("zh")));
        assert_eq!(into("车站在哪儿？", Tongue::of("zh"), Lang::En), (1, en));
        assert_eq!(into("¿Dónde está la estación?", en, Lang::En), (1, en));
    }

    #[test]
    fn what_was_typed_for_somebody_else_comes_back_in_the_persons_own_language() {
        let mut t = Typed::default();
        let es = Tongue::of("es");
        t.set("Peanuts too. It is serious.\n12:30", es, None, Lang::En);
        while t.translating() {
            assert_eq!(t.back(), None);
            let n = t.next().unwrap();
            assert!(!n.back);
            t.made(&n, format!("[{}]", n.text));
            // it is there to read, and nobody waits for the rest
            let _ = t.said();
            if n.at + 1 == 2 { break; }
        }
        let n = t.next().unwrap();
        assert!(n.back && !t.translating() && t.working && n.to.code == "en" && n.text.starts_with('['), "{}", n.text);
        // one more word: what is on its way back comes too late. It is finished
        // all the same: a piece stopped midway costs the models being read again
        t.set("Peanuts too. It is serious.\n12:30!", es, None, Lang::En);
        assert!(t.drafted(&n, "no") && !t.stands(&n));
        t.made(&n, "no".into());
        t.failed(&n, "no".into());
        assert_eq!(work(&mut t), Vec::<String>::new());
        let back = t.back().unwrap();
        assert!(back.contains("Peanuts too.") && back.ends_with("\n12:30!"), "{back}");
        // read by the person themselves, or long: not put back
        t.set("¿Dónde está la estación?", Tongue::of("en"), None, Lang::En);
        work(&mut t);
        assert_eq!(t.back(), None);
        t.set(&"All of it. ".repeat(60), es, None, Lang::En);
        work(&mut t);
        assert_eq!(t.back(), None);
        // it broke on the way back: the translation stands, with no error
        t.set("Thank you.", es, None, Lang::En);
        let n = t.next().unwrap();
        t.made(&n, "Gracias.".into());
        let n = t.next().unwrap();
        t.failed(&n, "broke".into());
        assert!(t.next().is_none() && t.error.is_none() && t.back().is_none() && t.said().0 == "Gracias.");
    }

    #[test]
    fn a_translation_without_the_word_that_matters_is_doubted() {
        let mut t = Typed::default();
        let (en, es) = (Tongue::of("en"), Tongue::of("es"));
        let mut made = |text: &str, into, theirs, made: &str| {
            t.clear();
            t.set(text, into, theirs, Lang::En);
            assert!(t.doubts().is_empty(), "nothing is made yet");
            let n = t.next().unwrap();
            t.made(&n, made.into());
            t.doubts().into_iter().map(|d| (d.said, d.meant)).collect::<Vec<_>>()
        };
        assert_eq!(made("Peanuts too.", es, None, "Las manzanas también."), [("peanuts".into(), "cacahuetes".into())]);
        assert_eq!(made("Peanuts too.", es, None, "Los cacahuetes también."), []);
        // the other one's answer
        assert_eq!(made("Sin huevo, por favor.", en, es, "With cheese, please."), [("huevos".into(), "eggs".into())]);
        assert_eq!(made("不要花生。", None, None, "Peanuts, please."), [("花生".into(), "peanuts".into())]);
    }
}

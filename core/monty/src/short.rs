//! The short form a box's model answers in (monty.md, On the member's box):
//! plain words, or `[p12]` to open a place, `[p12 p7]` when two fit. The first
//! word of an answer is then the first thing it writes, and a place is three
//! tokens: on a processor alone each token is a seventh of a second.
//!
//! The codes are the same for every member and message of one version of the
//! app, so what the model read of the start serves them all. A place only
//! opens a page. Items and actions are not in this form: theirs must be drawn
//! afresh for each message (Threats 2).
use crate::backend::ChoicePoint;
use crate::codes::CodeTable;
use crate::decision::{Args, Decision, Target};
use crate::margin::{self, Thresholds, Verdict};
use crate::prompt::escape;
use crate::types::{Guide, Registry};
use std::fmt::Write;

type Example = (&'static str, Result<&'static str, &'static str>);

/// Messages and what is written for them: a place, by its id, left out where it is not in the list, or an answer
pub const EXAMPLES: &[Example] = &[
    ("meine passwörter", Ok("passwords.vault")),
    ("where do I change my PIN?", Ok("settings.account")),
    ("Was heißt Gabel auf Englisch?", Err("Auf Englisch heißt Gabel „fork“.")),
    ("how do I get my pictures out of Google?", Ok("photos.import")),
    ("Merci beaucoup !", Err("Avec plaisir.")),
    ("inbox", Ok("mail.inbox")),
    ("did anyone write to me?", Ok("mail.inbox")),
    ("how long are deleted pictures kept?", Ok("photos.trash")),
    ("when do my passwords lock?", Ok("passwords.settings")),
    ("is my box full?", Ok("settings.storage")),
    ("write a line to thank Ben for the lift", Err("Thanks for the lift, Ben. You saved my morning!")),
    ("repos", Ok("git.repos")),
    ("what can you do?", Err("I answer questions, write short texts, and take you to any page of Commonty. Just say what you need.")),
    ("why is the sky blue?", Err("Air scatters blue light from the sun more than red, so blue reaches you from every side.")),
    ("Wer schrieb Faust?", Err("Faust ist von Johann Wolfgang von Goethe. Der erste Teil erschien 1808, der zweite 1832.")),
];

/// More of them for a small model: which of the two ways a message is answered is what it gets wrong
pub const MORE: &[Example] = &[
    ("how tall is the Eiffel Tower?", Err("The Eiffel Tower is about 330 metres tall.")),
    ("films for tonight", Ok("movies.all")),
    ("Welcher Fluss fließt durch Köln?", Err("Durch Köln fließt der Rhein.")),
    ("what is 6 times 7?", Err("6 times 7 is 42.")),
    ("how do I put a song in a playlist?", Ok("music.playlists")),
    ("who may open my passwords if I am ill?", Ok("passwords.emergency")),
    ("who invented the telephone?", Err("Alexander Graham Bell patented the telephone in 1876.")),
    ("how long do I cook rice?", Err("White rice takes about 12 to 15 minutes on a low heat, with the lid on. Let it stand for five minutes before you serve it.")),
    ("turn off an app", Ok("settings.apps")),
    ("pictures I deleted by mistake", Ok("photos.trash")),
    ("Quelle est la capitale du Portugal ?", Err("La capitale du Portugal est Lisbonne.")),
    ("a short text to say I am late", Err("Sorry, I am running ten minutes late. See you soon!")),
];

/// How something is done, with the guide it is in, for a provider's model
const HOW: &[(&str, &str, &str, &str)] = &[
    ("how do I add a folder of files?", "You can upload files and whole folders into Files.", "files.home", "apps/files/upload"),
    ("wie mache ich ein neues Album?", "In Fotos kannst du eigene Alben anlegen und Bilder hineinlegen.", "photos.albums", "apps/photos/albums"),
];

/// And messages of few words, or that sound like a question, whose answer is the page
const PAGES: &[Example] = &[
    ("write to Ben", Ok("mail.compose")),
    ("documents", Ok("files.home")),
    ("letters I wrote last week", Ok("mail.sent")),
    ("Alben", Ok("photos.albums")),
    ("is my phone's camera saved?", Ok("photos.backup")),
    ("get my logins out of Chrome", Ok("passwords.import-export")),
    ("start a new project's code", Ok("git.new-repo")),
];

/// What was less likely than this is not offered as a button
const LIKELY: f64 = 0.05;

/// How places are written
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `[p12]`: three tokens
    Codes,
    /// `[photos.timeline]`: a small model takes bare codes for each other
    Names,
    /// Names and guides, written by a model of a provider: nothing holds it
    /// to a form, so its words are read for them
    Free,
}

/// What a guide's name is written after
const GUIDE: &str = "guide:";

/// The seed of the codes: the lists themselves
fn seed(reg: &Registry) -> u64 {
    reg.places.iter().flat_map(|p| p.id.bytes().chain([0])).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

impl Form {
    /// What a place's code begins with
    pub fn open(self) -> &'static str {
        if self == Form::Codes { "[p" } else { "[" }
    }

    /// The places' codes
    pub fn codes(self, reg: &Registry) -> CodeTable {
        let mut t = CodeTable::build(&Registry { places: reg.places.clone(), ..Default::default() }, &[], seed(reg));
        if self != Form::Codes {
            // in the registry's own order: an app's places stand together
            t.place_order = reg.places.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
            t.places = reg.places.iter().map(|p| (p.id.clone(), p.id.clone())).collect();
        }
        t
    }

    fn examples(self) -> impl Iterator<Item = &'static Example> {
        EXAMPLES.iter().chain(if self == Form::Codes { &[] } else { MORE })
            // to a provider, how a thing is done is its guide's
            .filter(move |x| self != Form::Free || !x.0.starts_with("how do I"))
            .chain(if self == Form::Free { PAGES } else { &[] })
    }

    /// The start of the prompt: nothing in it is of the member
    pub fn start(self, reg: &Registry, codes: &CodeTable, guides: &[Guide]) -> String {
        let mut p = String::from(match self {
            Form::Names => crate::persona::ON_A_DEVICE,
            Form::Codes => crate::persona::ON_A_BOX,
            Form::Free => crate::persona::AT_A_PROVIDER,
        });
        if self == Form::Free {
            p.push_str(&crate::does::told(reg));
        }
        p.push_str("\n\nPLACES\n");
        for (c, i) in &codes.place_order {
            let x = &reg.places[*i];
            let _ = writeln!(p, "{c} {}: {}", escape(&x.title), escape(&x.description));
        }
        if self == Form::Free && !guides.is_empty() {
            p.push_str("\nGUIDES\n");
            for g in guides {
                let _ = writeln!(p, "{GUIDE}{} {}: {}", escape(&g.id), escape(&g.title), escape(&g.description));
            }
        }
        p.push_str("\nEXAMPLES\n");
        for (m, to) in self.examples() {
            let _ = match to {
                Ok(id) => match codes.places.iter().find(|(_, i)| i == id) {
                    Some((c, _)) => writeln!(p, "{m} => [{c}]"),
                    None => Ok(()),
                },
                Err(words) => writeln!(p, "{m} => {words}"),
            };
        }
        for (m, words, place, id) in HOW.iter().filter(|(.., id)| self == Form::Free && guides.iter().any(|g| g.id == *id)) {
            let _ = writeln!(p, "{m} => {words}\n[{place} {GUIDE}{id}]");
        }
        p
    }

    pub fn grammar(self, codes: &CodeTable) -> String {
        if self == Form::Free {
            return String::new();
        }
        let mut g = String::from("root ::= ");
        if !codes.place_order.is_empty() {
            g.push_str("\"[\" place ( \" \" place )? \"]\" | ");
        }
        // a small model would write names among its words, which open nothing there
        g.push_str(if self == Form::Names { "[^\\[\\x00-\\x1f] ( [^\\[\\x00-\\x1f] | \"\\n\" )*\n" } else { "[^\\[\\x00-\\x1f] ( [^\\x00-\\x1f] | \"\\n\" )*\n" });
        if !codes.place_order.is_empty() {
            let all: Vec<String> = codes.place_order.iter().map(|(c, _)| format!("\"{c}\"")).collect();
            let _ = writeln!(g, "place ::= {}", all.join(" | "));
        }
        g
    }
}

/// The places written, the likeliest first; None: it is an answer in words
fn places(text: &str, codes: &CodeTable, choices: &[ChoicePoint], t: &Thresholds) -> Option<Vec<String>> {
    let inside = text.strip_prefix('[')?.split(']').next()?;
    let mut found: Vec<String> = inside.split(' ').filter_map(|c| codes.places.get(c).cloned()).collect();
    if found.len() == 1 {
        // its own doubt is asked, not hidden
        let doubt = choices.first().filter(|c| margin::check_point(c, t) != Verdict::Clear);
        for (c, _) in doubt.iter().flat_map(|c| &c.options).filter(|(_, p)| *p >= LIKELY) {
            if let Some(id) = codes.places.get(c).filter(|id| !found.contains(id)) {
                found.push(id.clone());
            }
        }
    }
    found.truncate(3);
    Some(found)
}

/// The place a small model names among its words ("open **photos.import** and
/// choose"): steps it makes up, where the page is the answer. `whole`: no
/// more words come
pub fn named(words: &str, codes: &CodeTable, whole: bool) -> Option<String> {
    let of_a_name = |c: char| c.is_ascii_alphanumeric() || c == '-';
    codes.place_order.iter().map(|(name, _)| name).find_map(|name| {
        words.match_indices(name.as_str()).find(|(i, _)| {
            let after = words[i + name.len()..].chars().next();
            !words[..*i].ends_with(|c| of_a_name(c) || c == '.') && after.map_or(whole, |c| !of_a_name(c))
        })?;
        codes.places.get(name).cloned()
    })
}

/// What a model held to no form wrote
#[derive(Debug, Default, PartialEq)]
pub struct Free {
    pub words: String,
    /// ids of places, in the order written
    pub places: Vec<String>,
    /// ids of guides
    pub guides: Vec<String>,
    /// what it would do, checked (does.rs)
    pub does: Option<(String, Args)>,
}

/// Brackets that hold only names of the list are taken for them, wherever
/// they stand; all else is words. `whole`: no more comes. Before that, what
/// may still become a name is not in the words yet
pub fn free(text: &str, reg: &Registry, codes: &CodeTable, guides: &[Guide], whole: bool) -> Free {
    let mut f = Free::default();
    // a line that is to be done is never told as words, understood or not
    let mut rest = match crate::does::begins(text, whole) {
        Some(at) => {
            f.does = whole.then(|| crate::does::parse(&text[at..], reg)).flatten();
            &text[..at]
        }
        None => text,
    };
    while let Some(at) = rest.find('[') {
        f.words.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(']') else {
            if !whole && rest.len() < 200 {
                return f;
            }
            break;
        };
        let names: Vec<&str> = rest[1..end].split([' ', ',']).filter(|n| !n.is_empty()).collect();
        let guide = |n: &str| n.strip_prefix(GUIDE).and_then(|id| guides.iter().find(|g| g.id == id));
        // one made up in the same form is taken out too: it leads nowhere
        let app = |n: &str| n.split_once('.').is_some_and(|(app, page)| !page.is_empty() && page.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') && codes.places.keys().any(|k| k.split('.').next() == Some(app)));
        let ours = |n: &str| codes.places.contains_key(n) || n.starts_with(GUIDE) || app(n);
        if names.is_empty() || !names.iter().all(|n| ours(n)) {
            f.words.push_str(&rest[..=end]);
        } else {
            for n in names {
                if let Some(p) = codes.places.get(n).filter(|p| !f.places.contains(p)) {
                    f.places.push(p.clone());
                }
                if let Some(g) = guide(n).filter(|g| !f.guides.contains(&g.id)) {
                    f.guides.push(g.id.clone());
                }
            }
            f.words.truncate(f.words.trim_end_matches(' ').len());
        }
        rest = &rest[end + 1..];
    }
    f.words.push_str(rest);
    if whole {
        f.words = f.words.trim().into();
        // a page's name and nothing else, its brackets forgotten
        if let Some(p) = codes.places.get(&f.words).filter(|_| f.places.is_empty()) {
            f.places.push(p.clone());
            f.words.clear();
        }
        // or one it made up: no answer
        if f.words.strip_prefix('[').and_then(|w| w.strip_suffix(']')).is_some_and(|w| w.starts_with(|c: char| c.is_ascii_lowercase()) && w.bytes().all(|b| b.is_ascii_lowercase() || b".-:/".contains(&b))) {
            f.words.clear();
        }
        f.places.truncate(3);
        f.guides.truncate(2);
    }
    f
}

pub enum Written {
    Words(String),
    Places(Vec<Decision>),
}

pub fn parse(text: &str, codes: &CodeTable, choices: &[ChoicePoint], t: &Thresholds) -> Written {
    match places(text, codes, choices, t) {
        Some(all) => Written::Places(all.into_iter().map(|place| Decision::Go { target: Target { place, item: None }, alt: None }).collect()),
        None => Written::Words(text.trim().into()),
    }
}

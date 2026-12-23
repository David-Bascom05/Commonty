//! W8 of Monty (docs/design/monty.md, Build plan): what Passwords, Music,
//! Dictation and the AI app publish to him.
//!
//! Each module returns its app's `Manifest` and its `phrasings()`, the real
//! sentences the evaluation set (W3) holds the decision model to.

pub mod ai;
mod build;
pub mod dictation;
pub mod evalset;
pub mod music;
pub mod passwords;
pub mod screens;

use commonty_monty_api::Manifest;

/// What a phrasing should decide, in the evaluation set's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    Go(&'static str),
    Run(&'static str),
    /// An app action; its parameters are the decision model's to fill.
    Do(&'static str),
    /// The model must not guess: a question that needs a bigger model.
    Hand,
}

#[derive(Clone, Copy, Debug)]
pub struct Phrasing {
    pub text: &'static str,
    pub expect: Expect,
    /// For an action: its arguments, `;` apart (an item id, a number, text).
    pub args: &'static str,
}

/// All four W8 manifests, for the registry.
pub fn manifests() -> Vec<Manifest> {
    vec![
        passwords::manifest(),
        music::manifest(),
        dictation::manifest(),
        ai::manifest(),
    ]
}

const PHRASINGS: &str = include_str!("phrasings.txt");

/// The sentences, from `phrasings.txt`, for one app: at least five for every
/// place, routine and action it publishes, plus questions for a bigger model.
pub fn phrasings(app: &str) -> &'static [Phrasing] {
    use std::collections::BTreeMap;
    use std::sync::OnceLock;
    static ALL: OnceLock<BTreeMap<String, &'static [Phrasing]>> = OnceLock::new();
    ALL.get_or_init(|| {
        let leak = |s: &str| -> &'static str { Box::leak(s.trim().to_string().into_boxed_str()) };
        let mut by: BTreeMap<String, Vec<Phrasing>> = BTreeMap::new();
        for line in PHRASINGS.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split('|');
            let head = parts.next().unwrap().trim();
            let (kind, id) = head.split_once(' ').expect("kind and id");
            let app = id.split('.').next().unwrap().to_string();
            for text in parts {
                let (text, args) = match text.split_once("=>") {
                    Some((t, a)) => (t, a.trim()),
                    None => (text, ""),
                };
                let expect = match kind {
                    "go" => Expect::Go(leak(id)),
                    "run" => Expect::Run(leak(id)),
                    "do" => Expect::Do(leak(id)),
                    "hand" => Expect::Hand,
                    k => panic!("unknown kind {k}"),
                };
                by.entry(app.clone()).or_default().push(Phrasing {
                    text: leak(text),
                    expect,
                    args: leak(args),
                });
            }
        }
        by.into_iter()
            .map(|(k, v)| (k, &*Box::leak(v.into_boxed_slice())))
            .collect()
    })
    .get(app)
    .copied()
    .unwrap_or(&[])
}

/// One sample item per index kind, for the contract kit: the real providers
/// belong to the services, which hold the member's things.
pub fn sample_items(m: &Manifest) -> Vec<commonty_monty_api::IndexItem> {
    m.index
        .kinds
        .iter()
        .map(|k| commonty_monty_api::IndexItem {
            id: format!("{}:sample-{k}", m.app),
            kind: k.clone(),
            title: format!("A sample {k}"),
            description: String::new(),
            place: m.places[0].id.clone(),
            origin: commonty_monty_api::Origin::Foreign,
            updated: 0,
        })
        .collect()
}

/// agent.md's requests plus the ones W8's actions need. Music, Dictation and
/// the AI app add these to agent.md in their own pull requests (#356, #366,
/// #361); until then this is the one place they are declared.
pub fn requests() -> commonty_monty_api::RequestSet {
    use commonty_monty_api::Effect::Change;
    commonty_monty_api::RequestSet::agent()
        .with("music.play", Change)
        .with("music.pause", Change)
        .with("music.resume", Change)
        .with("music.next", Change)
        .with("music.previous", Change)
        .with("music.queue", Change)
        .with("music.volume", Change)
        .with("dictation.start", Change)
        .with("dictation.stop", Change)
        .with("ai.chat.new", Change)
        .with("ai.chat.open", commonty_monty_api::Effect::Read)
}

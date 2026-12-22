//! W8 of Monty (docs/design/monty.md, Build plan): what Passwords, Music,
//! Dictation and the AI app publish to him.
//!
//! Each module returns its app's `Manifest` and its `phrasings()`, the real
//! sentences the evaluation set (W3) holds the decision model to.

pub mod ai;
mod build;
pub mod dictation;
pub mod music;
pub mod passwords;

use commonty_monty_api::Manifest;

/// What a phrasing should decide, in the evaluation set's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    Go(&'static str),
    Run(&'static str),
    /// The model must not guess: a question that needs a bigger model.
    Hand,
}

#[derive(Clone, Copy, Debug)]
pub struct Phrasing {
    pub text: &'static str,
    pub expect: Expect,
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

pub fn phrasings(app: &str) -> &'static [Phrasing] {
    match app {
        "passwords" => passwords::phrasings(),
        "music" => music::phrasings(),
        "dictation" => dictation::phrasings(),
        "ai" => ai::phrasings(),
        _ => &[],
    }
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

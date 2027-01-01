//! One registry for the whole app (docs/design/monty.md, Registration).
//!
//! Every service publishes its manifest in its own crate; this crate gathers
//! them, validates them together (one manifest per app, every place a routine
//! names exists, no id twice) and says which apps this build has. A manifest
//! for an app that is not in the build (Music, Dictation, AI, Pages,
//! Projects, until their apps land; Passwords went live when its app landed) is built and tested but stays
//! quiet: its places, routines and actions are listed only for a space whose
//! services include it, and `Present` does not.

pub use commonty_monty_api as api;
/// What Monty does in the photo that is open, and plain requests for it
pub use commonty_photos_monty::editor::{heard, ALL as IN_EDITOR};
use commonty_monty_api::{Effect, Limits, Manifest, Problem, Registry, RequestSet, SpaceView};

/// The services that exist in this build of the app. A manifest's `needs` is
/// checked against these and the member's Settings, Apps switches: an app that
/// is not here publishes nothing to the panel.
pub const PRESENT: &[&str] = &[
    "files", "photos", "movies", "mail", "git", "settings", "backups", "network", "devices",
    "computers", "games", "home", "help", "passwords",
];

/// Apps whose manifests are written and tested but whose app is not there yet.
pub const NOT_YET: &[&str] = &["music", "dictation", "ai", "pages", "projects"];

fn add(set: &mut RequestSet, from: &RequestSet) {
    for name in from.names() {
        if let Some(f) = from.floor(name) {
            *set = std::mem::replace(set, RequestSet::agent()).with(name, f);
        }
    }
}

/// agent.md's requests and the ones each workstream names that it does not
/// list yet (each is added to agent.md in that service's own pull request).
pub fn requests() -> RequestSet {
    let mut s = RequestSet::agent();
    let mut put = |extra: Vec<(&str, Effect)>| {
        for (n, e) in extra {
            s = std::mem::replace(&mut s, RequestSet::agent()).with(n, e);
        }
    };
    put(commonty_git_monty::requests());
    put(commonty_projects_monty::requests());
    put(commonty_pages_monty::requests());
    add(&mut s, &commonty_monty_w9::requests());
    add(&mut s, &commonty_monty_w8::requests());
    add(&mut s, &commonty_monty_docs::help::requests());
    s
}

/// Every manifest, the not-yet apps' included.
pub fn manifests() -> Vec<Manifest> {
    let mut v = vec![commonty_monty_w5::files::manifest(), commonty_photos_monty::manifest(), commonty_movies_monty::manifest()];
    v.push(commonty_mail::monty::manifest());
    v.push(commonty_git_monty::manifest());
    v.push(commonty_projects_monty::manifest());
    v.push(commonty_pages_monty::manifest());
    v.extend(commonty_monty_w8::manifests());
    v.extend([
        commonty_monty_w9::settings(),
        commonty_monty_w9::backups(),
        commonty_monty_w9::network(),
        commonty_monty_w9::devices(),
        commonty_monty_w9::computers(),
        commonty_monty_w9::games(),
        commonty_monty_w9::home(),
    ]);
    v
}

/// The one registry, validated as a whole.
pub fn registry() -> Result<Registry, Vec<Problem>> {
    Registry::new(manifests(), &requests(), &Limits::default())
}

/// The space the member is in, with the services this build has.
pub fn space() -> SpaceView {
    SpaceView::new(PRESENT)
}

/// The registry the app runs on: the manifests of the apps this build has.
/// The not-yet apps are left out until their app lands (then `NOT_YET` loses
/// the name, and nothing else changes). Validated as a whole: a present app's
/// routine that went to a place of an absent one would fail here.
pub fn live() -> Result<Registry, Vec<Problem>> {
    let ms = manifests().into_iter().filter(|m| !NOT_YET.contains(&m.app.as_str())).collect();
    Registry::new(ms, &requests(), &Limits::default())
}

/// The space with the apps the member (or an organisation, for its space)
/// has switched off in Settings, Apps taken away: their places, tours and
/// actions are not listed. Names that are not services of this build are
/// ignored.
pub fn space_without<S: AsRef<str>>(off: &[S]) -> SpaceView {
    let on: Vec<&str> = PRESENT.iter().copied().filter(|p| !off.iter().any(|o| o.as_ref() == *p)).collect();
    SpaceView::new(&on)
}

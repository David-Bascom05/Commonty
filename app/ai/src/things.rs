//! The person's own things in a chat (docs/design/ai.md, Your data in chat):
//! which apps may be asked and what may leave, and the passages that go with
//! a question. The apps give their texts on this device; nothing is asked of
//! a box for it, and nothing found is kept but the names of what was sent.
use commonty_ai::chat::Thing;
use commonty_ai::context::{self, Index, Look, BUDGET};
use commonty_ai::provenance::Provenance;
use commonty_ai::route::{Limit, Passage, Route, ServiceRoutes, Settings};
use commonty_app_device::hooks;
use commonty_app_device::sitting::Sitting;
use serde_json::Value;

/// The apps that can be asked; each is off until the person turns it on
pub const APPS: &[&str] = &["files", "pages", "mail"];
/// Tokens of passages for a model on the person's own hardware, which reads slowly
const HERE: usize = 1500;

/// `{app: "off" | "own" | "all"}` into the settings: "own" is their devices and
/// boxes, "all" a provider and ChatGPT too
pub fn choose(s: &mut Settings, chosen: &Value) -> Result<(), String> {
    for (app, to) in chosen.as_object().ok_or("which apps")? {
        if !APPS.contains(&app.as_str()) {
            return Err("not an app that can be asked".into());
        }
        s.services.insert(app.clone(), routes(to)?);
    }
    Ok(())
}

pub fn routes(to: &Value) -> Result<ServiceRoutes, String> {
    match to.as_str() {
        Some("off") => Ok(ServiceRoutes::default()),
        Some("own") => Ok(ServiceRoutes { on: true, ..Default::default() }),
        Some("all") => Ok(ServiceRoutes { on: true, providers: true, ..Default::default() }),
        _ => Err("where it may go".into()),
    }
}

/// Whether an app's things may go where a chat's answers come from. The person's own hardware is one place: an
/// answer may come from the device where the box is away. Beside a search nothing goes: what a mail or a file
/// says could make the model put another one's words into it. What is remembered is the person's own words, as the
/// chat is
pub(crate) fn may_go(settings: &Settings, pin: &Limit, search: bool, app: &str) -> bool {
    let to = settings.service(app);
    if pin.provider.is_some() { (!search || app == crate::memory::NAME) && to.allows(Route::Provider) } else { to.allows(Route::Device) && to.allows(Route::Own) }
}

/// The passages for `question`, from the apps turned on. `on` is asked again
/// and again: once it says no, nothing is found
pub(crate) fn passages(s: &Sitting, settings: &Settings, pin: &Limit, question: &str, on: &dyn Fn() -> bool) -> Vec<Passage> {
    let Some(mut look) = Look::of(question) else { return vec![] };
    let asked: Vec<_> = APPS.iter().filter(|app| settings.service(app).on).collect();
    let each = |app: &str, r: Result<(), String>| {
        if let Err(e) = r {
            eprintln!("AI: {app} could not be looked through: {e}");
        }
    };
    let on = || on() && s.now();
    for app in &asked {
        each(app, hooks::texts(s.device(), app, None, &mut |t| {
            look.see(app, t.id, t.title, t.text);
            on()
        }));
    }
    let best = look.best();
    let mut index = Index::default();
    for app in &asked {
        let Some(wanted) = best.get(**app) else { continue };
        each(app, hooks::texts(s.device(), app, Some(wanted), &mut |t| {
            context::read(&mut index, app, t.id, t.title, t.text);
            on()
        }));
    }
    if !on() {
        return vec![];
    }
    look.passages(&index, if pin.provider.is_some() { BUDGET } else { HERE })
}

/// What was sent, by name: of `found`, what the route let through
pub(crate) fn sent(found: &[Thing], p: &Provenance) -> Vec<Thing> {
    found.iter().filter(|t| p.used.iter().any(|u| u.service == t.service && u.items.contains(&t.item))).cloned().collect()
}

pub(crate) fn names(found: &[Passage]) -> Vec<Thing> {
    let mut all: Vec<Thing> = vec![];
    for p in found {
        if !all.iter().any(|t| t.service == p.service && t.item == p.item) {
            all.push(Thing { service: p.service.clone(), item: p.item.clone(), title: p.title.clone() });
        }
    }
    all
}

//! Who answers as Monty (docs/design/monty.md, Who answers): what the person
//! chose for him, or, until they do, what their last chat was asked of. It
//! never becomes another by itself.
use crate::{at_provider, boxes, chatgpt, AiDevice, AppRunner, Https, APP};
use commonty_ai::chatgpt as api;
use commonty_ai::engine::Runner;
use commonty_ai::keep::Loaded;
use commonty_ai::route::{Limit, Route};
use commonty_ai::runtime::backend::{Done, Event, Flow, Job};
use commonty_app_device::device::Device;
use commonty_app_device::saves::NotSaved;
use serde_json::{json, Value};

/// The person's choice for him, alone in its file: an app that does not know
/// it would drop it from AI's settings as it writes those
pub const CHOICE: &str = "ai/monty";
/// Said where the choice is there and cannot be read
pub const UNREAD: &str = "Your choice of who answers can't be read now. Pick one";

#[derive(Clone, Debug, PartialEq)]
pub enum By {
    /// a choice is there and cannot be read: nobody is asked until the person picks
    Unread,
    /// the person's box. `sure`: it was chosen, or is known to have its model
    Own { sure: bool },
    /// this device's model; none: it was chosen and is not here
    Device(Option<String>),
    /// a company: the choice, and what the person calls it
    Provider(Limit, String),
}

impl By {
    pub fn away(&self) -> bool {
        matches!(self, By::Provider(..))
    }
    /// Told apart from another
    pub fn id(&self) -> String {
        match self {
            By::Unread => "unread".into(),
            By::Own { .. } => "own".into(),
            By::Device(m) => format!("device {}", m.as_deref().unwrap_or("")),
            By::Provider(l, _) => format!("provider {} {}", l.provider.as_deref().unwrap_or(""), l.model.as_deref().unwrap_or("")),
        }
    }
    /// As the panel names it
    pub fn name(&self) -> String {
        match self {
            By::Own { sure: true } => "your box".into(),
            // nobody is known yet
            By::Own { sure: false } | By::Unread => String::new(),
            By::Device(_) => "this device".into(),
            By::Provider(_, n) => n.clone(),
        }
    }
    pub fn view(&self) -> Value {
        // `value`: as the page's list of who can answer has it (state.js, valueOf)
        let value = match self {
            By::Unread => None,
            By::Own { .. } => Some("own".into()),
            By::Device(_) => Some(String::new()),
            By::Provider(l, _) => Some(format!("{}\n{}", l.provider.as_deref().unwrap_or(""), l.model.as_deref().unwrap_or(""))),
        };
        json!({ "id": self.id(), "name": self.name(), "away": self.away(), "value": value })
    }
}

fn last_chat(d: &Device) -> Limit {
    d.ai_chats().ok().and_then(|all| serde_json::from_value(all.first()?["pin"].clone()).ok()).unwrap_or_default()
}

/// What was chosen; none, or nothing yet: as the last chat. Of two devices'
/// choices the newest counts, and an older one is not waited for
pub fn choice(d: &Device) -> Loaded<Option<Limit>> {
    match d.saves(APP).read(CHOICE) {
        Ok(None) => Loaded::Missing,
        Ok(Some(t)) => serde_json::from_slice::<Value>(&t.bytes).ok().and_then(|v| chosen(v.get("pin")?).ok()).map_or(Loaded::Unreadable, Loaded::Value),
        Err(_) => Loaded::Unreadable,
    }
}

/// Kept in place of the one before, also of one that cannot be read: the
/// person has just picked
pub fn choose(d: &Device, pin: Option<Limit>) -> Result<(), String> {
    commonty_app_core::apps::declared(APP, CHOICE)?;
    let bytes = serde_json::to_vec(&json!({ "pin": pin })).map_err(|e| e.to_string())?;
    let mut last = NotSaved::Changed;
    for _ in 0..3 {
        let on = d.saves(APP).read(CHOICE).ok().flatten().map(|t| t.stamp);
        match d.saves(APP).save_now(CHOICE, &bytes, on) {
            Ok(_) => return Ok(()),
            Err(e) => last = e,
        }
        if last != NotSaved::Changed {
            break;
        }
    }
    Err(last.to_string())
}

/// For the settings page: `known` is false where the choice cannot be read
pub fn choice_view(d: &Device) -> Value {
    match choice(d) {
        Loaded::Unreadable => json!({ "pin": null, "known": false }),
        l => json!({ "pin": l.for_view(None), "known": true }),
    }
}

pub fn by(d: &Device) -> By {
    let set = d.ai_settings();
    if !set.on {
        return By::Own { sure: false };
    }
    let pin = match choice(d) {
        Loaded::Unreadable => return By::Unread,
        l => l.for_view(None).unwrap_or_else(|| last_chat(d)),
    };
    if let Some(id) = &pin.provider {
        let name = if id == api::ID { api::NAME.into() } else { d.ai_keys().iter().find(|k| k.id == *id).map_or("a removed key".into(), |k| k.name.clone()) };
        return By::Provider(pin, name);
    }
    match pin.routes.as_deref() {
        Some([Route::Own]) => By::Own { sure: true },
        Some([Route::Device]) => By::Device(crate::on_this_device(d)),
        // a box known to have its model first; one still to be looked for is
        // not waited for where this device can answer
        _ if boxes::known_own(d).is_some() => By::Own { sure: true },
        _ => crate::on_this_device(d).map_or(By::Own { sure: false }, |m| By::Device(Some(m))),
    }
}

/// `job` asked of the provider or plan the person chose
pub fn ask_away(d: &Device, pin: &Limit, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, String> {
    let (Some(id), Some(model)) = (pin.provider.as_deref(), pin.model.as_deref().filter(|m| !m.is_empty())) else { return Err("Pick a model for Monty".into()) };
    if id == api::ID {
        chatgpt::ready(d)?;
    }
    let keys = d.ai_keys();
    AppRunner { device: d, remember: false, keys: &keys, http: &Https }.run(&at_provider(id, model), job, out).map(|(done, _)| done)
}

/// What `set` may take for him; none: as the last chat
pub fn chosen(v: &Value) -> Result<Option<Limit>, String> {
    let pin: Option<Limit> = serde_json::from_value(v.clone()).map_err(|_| "who answers as Monty")?;
    match &pin {
        Some(p) if p.provider.is_some() && p.model.as_deref().is_none_or(str::is_empty) => Err("Pick a model for Monty".into()),
        Some(p) if p.provider.is_none() && !matches!(p.routes.as_deref(), Some([Route::Own | Route::Device])) => Err("who answers as Monty".into()),
        _ => Ok(pin),
    }
}

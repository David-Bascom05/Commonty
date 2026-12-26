//! Who answers as Monty (docs/design/monty.md, Who answers): what the person
//! chose for him, or, until they do, what their last chat was asked of. It
//! never becomes another by itself.
use crate::{at_provider, boxes, chatgpt, AiDevice, AppRunner, Https};
use commonty_ai::chatgpt as api;
use commonty_ai::engine::Runner;
use commonty_ai::route::{Limit, Route};
use commonty_ai::runtime::backend::{Done, Event, Flow, Job};
use commonty_app_device::device::Device;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum By {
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
            By::Own { sure: false } => String::new(),
            By::Device(_) => "this device".into(),
            By::Provider(_, n) => n.clone(),
        }
    }
    pub fn view(&self) -> Value {
        // `value`: as the page's list of who can answer has it (state.js, valueOf)
        let value = match self {
            By::Own { .. } => "own".into(),
            By::Device(_) => String::new(),
            By::Provider(l, _) => format!("{}\n{}", l.provider.as_deref().unwrap_or(""), l.model.as_deref().unwrap_or("")),
        };
        json!({ "id": self.id(), "name": self.name(), "away": self.away(), "value": value })
    }
}

fn last_chat(d: &Device) -> Limit {
    d.ai_chats().ok().and_then(|all| serde_json::from_value(all.first()?["pin"].clone()).ok()).unwrap_or_default()
}

pub fn by(d: &Device) -> By {
    let set = d.ai_settings();
    if !set.on {
        return By::Own { sure: false };
    }
    let pin = set.monty.clone().unwrap_or_else(|| last_chat(d));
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

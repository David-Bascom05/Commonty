// The walk's recovery contact (docs/design/recovery-contacts.md), made up:
// not shown until a step says so, as in the app while the fleet takes none
use commonty_app_recovery::Ask;
use serde_json::{json, Value};
use std::sync::Mutex;

#[derive(Default)]
struct World {
    shows: bool,
    // the contact's state, and the wait
    contact: Option<(&'static str, u16)>,
    off: bool,
    photos: bool,
}

static WORLD: Mutex<World> = Mutex::new(World { shows: false, contact: None, off: false, photos: false });

pub fn set(value: &Value) {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(shows) = value["contacts"].as_bool() {
        *w = World { shows, ..Default::default() };
    }
    if value["contactAsks"] == true {
        w.contact = w.contact.map(|(_, days)| ("asks", days));
    }
}

// as the status has it
pub fn view() -> Value {
    let w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    w.contact.map_or(Value::Null, |(state, days)| json!({ "state": state, "since": super::walk::now(), "until": super::walk::now() + u64::from(days) * 86_400, "days": days, "byPerson": false, "byMe": true }))
}

/// Read as the app reads it, so an action the page words wrongly fails here
pub fn recovery(action: &Value) -> Result<Value, String> {
    let ask: Ask = serde_json::from_value(action.clone()).map_err(|e| e.to_string())?;
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    match ask {
        Ask::List => {}
        Ask::Shows => return Ok(json!({ "shows": w.shows })),
        Ask::Name { pin, days, .. } => {
            if pin.is_none_or(|p| p.is_empty()) {
                return Err("type the device PIN".into());
            }
            w.contact = Some(("invited", days));
        }
        Ask::No => w.contact = w.contact.map(|(_, days)| ("refused", days)),
        Ask::End => w.contact = None,
        Ask::Switch { on } => w.off = !on,
        Ask::App { on, .. } => w.photos = on,
        Ask::Open { .. } | Ask::AskThem { .. } | Ask::Look { .. } | Ask::Thing { .. } | Ask::Save { .. } => return Err("not in the walk".into()),
    }
    let now = super::walk::now();
    let contact = w.contact.map(|(state, days)| json!({ "id": "aa".repeat(32), "name": "ann", "state": state, "since": now, "until": now + u64::from(days) * 86_400, "days": days }));
    let app = |a: &str| json!({ "app": a, "on": a == "photos" && w.photos, "chosen": a == "photos" && w.photos, "can": a == "photos", "state": if a == "photos" { "kept" } else { "" }, "inside": 1204 });
    let apps = ["photos", "files", "passwords"].map(app);
    Ok(json!({ "shows": w.shows, "me": "david", "contact": contact, "on": !w.off, "waits": [14, 30, 60, 90], "apps": apps, "oldApp": false, "boxes": 2,
        "friends": [{ "id": "aa".repeat(32), "name": "ann" }], "theirs": [] }))
}

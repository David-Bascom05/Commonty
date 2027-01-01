//! For other apps' tests: a yes as the page gives it, to the invitation it showed
use crate::org::OrgExt;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use serde_json::{json, Value};

/// `d` says yes to its invitation to `id`, with the invitation it was shown
/// (Settings' page sends that too): an answer without it is refused
pub fn agree(d: &Device, id: &str) -> Value {
    let spaces = d.org(&Org::Spaces).unwrap();
    let shown = spaces["invited"].as_array().and_then(|all| all.iter().find(|i| i["id"] == id)).unwrap_or_else(|| panic!("no invitation to {id}: {spaces}"))["shown"].clone();
    d.org(&serde_json::from_value::<Org>(json!({ "do": "answer", "id": id, "shown": shown, "yes": true })).unwrap()).unwrap()
}

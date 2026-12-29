//! Pictures in a text (docs/design/projects.md, Comments): the text holds
//! `![name](address)`, and the address is the picture's name in the account's
//! storage, `.commonty/projects/<team>/f/<random>`. One is on this device's
//! disk when `add` returns, and goes to storage behind that (kept.rs, as a
//! page's files), so it waits for no sync and no box
use crate::{new_id, with, APP};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use commonty_app_device::device::Device;
use commonty_app_device::kept::KeptFiles;
use commonty_app_device::sitting::Sitting;
use serde_json::{json, Value};

/// It goes through the window's memory
pub(crate) const MOST: usize = 20_000_000;

// by its first bytes, whatever it was called; only what a window draws and
// runs nothing of
fn mime(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

// the random part of a picture's address; None for every other name
fn id(name: &str) -> Option<&str> {
    let (_, id) = name.strip_prefix(".commonty/projects/")?.split_once("/f/")?;
    (commonty_app_core::names::keeper(name) == Some(APP)).then_some(id)
}

/// Whether a name is a picture's address
pub(crate) fn is_one(name: &str) -> bool {
    id(name).is_some()
}

pub(crate) fn kept(device: &Device) -> KeptFiles {
    KeptFiles { app: APP, dir: device.dir.join(APP), id: |name| id(name).map(str::to_string) }
}

pub fn add(device: &Device, who: &str, a: &Value) -> Result<Value, String> {
    let team = a["team"].as_str().unwrap_or("");
    if !with(device, who, |w| w.teams.iter().any(|t| t.team.id == team))? {
        return Err("That team is not here".into());
    }
    let text = a["base64"].as_str().unwrap_or("");
    if text.len() / 4 * 3 > MOST + 3 {
        return Err("A picture can be up to 20 MB".into());
    }
    let bytes = STANDARD.decode(text).map_err(|_| "That is not a picture")?;
    mime(&bytes).ok_or("Only PNG, JPEG, GIF and WebP pictures can be put in a text")?;
    let name = format!(".commonty/projects/{team}/f/{}", new_id());
    let seal = device.read_copy()?.device_key().seal_public();
    kept(device).keep(&seal, &name, &mut bytes.as_slice())?;
    device.behind(APP, |s: &Sitting| kept(s.device()).give_now(s.device()));
    Ok(json!({ "url": name }))
}

pub fn show(device: &Device, a: &Value) -> Result<Value, String> {
    device.unlocked_here()?;
    // nothing but a picture of Projects is read by its address
    let name = a["name"].as_str().unwrap_or("");
    let bytes = match kept(device).read(device, name) {
        // another person's, of a shared team
        Err(_) if is_one(name) => crate::together::pictures::read(device, name)?,
        own => own?,
    };
    let mime = mime(&bytes).ok_or("That is not a picture")?;
    Ok(json!({ "mime": mime, "base64": STANDARD.encode(bytes) }))
}

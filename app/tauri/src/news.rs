//! What two apps know together and a person is told outside the window: an album
//! of Photos that a friend shared with them (docs/design/people.md, Told outside
//! the window). Neither app knows the other
use crate::services::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_shared_notify::Note;

struct News;

impl Service for News {
    // it holds nothing
    fn forget(&self, _: &Device, _: u64) {}
    fn shared_listed(&self, device: &Device) {
        device.behind("news", |s| {
            if let Err(e) = albums(s.device()) {
                eprintln!("news: shared albums are looked at again at the next sync: {e}");
            }
        });
    }
}

fn albums(device: &Device) -> Result<(), String> {
    let new = device.shared_new()?;
    if new.is_empty() || !device.app_on("photos") {
        return Ok(());
    }
    let friends = device.people_friends()?;
    let names = device.users()?.display_state().0;
    let notes = new.into_iter().filter(|a| friends.contains(&a.by)).filter_map(|a| Some(Note {
        app: commonty_app_people::APP_LIST,
        kind: "albums",
        id: format!("album {}", a.album),
        title: format!("{} shared an album with you", names.username(&a.by)?),
        text: a.name,
        place: serde_json::json!({ "screen": "photoShared", "album": a.album }),
    }));
    device.say(notes.collect());
    Ok(())
}

pub fn register() {
    hooks::register("news", &News);
}

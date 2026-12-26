//! Settings, Hardware: the member's own boxes and the account's storage
//! (docs/design/accounts.md, Privacy and Storage limits). "This box is mine"
//! records live at the storage Worker, sealed to this account's devices
//! (storage's mine.rs); every request about one is signed by its slot's own
//! key, so the Worker cannot tell whose it is
use crate::device::Device;
use crate::hooks::BoxSeen;
use commonty_accounts_core::usage;
use commonty_app_core::commands::{BoxView, Usage};
use commonty_storage::client::Client;
use commonty_storage::mine::MyBox;
use commonty_storage_net::mine::{self, WorkerSlots};
use commonty_storage_net::remote::parse_spec;

/// What the account was granted beyond its boxes: none is granted yet, so
/// the limit is what its boxes give (accounts.md, Storage limits)
const GRANTED: u64 = 0;

fn slots(c: &Client) -> Result<WorkerSlots, String> {
    let base = crate::net::relay(c)
        .ok_or("the storage service is not known yet: no box is reached through it")?;
    Ok(WorkerSlots::new(&base, c.device_key()))
}

impl Device {
    fn shown(&self, b: MyBox) -> BoxView {
        BoxView {
            up: b.place.is_some_and(|p| self.net.answering(p)),
            id: b.id,
            name: b.name,
            added: b.added,
            leaving: false,
        }
    }

    pub fn my_boxes(&self) -> Result<Vec<BoxView>, String> {
        let boxes = self.with_client(|c| mine::list_boxes(c, &slots(c)?))?;
        Ok(boxes.into_iter().map(|b| self.shown(b)).collect())
    }

    /// Their storage keys, as far as this device's catalog has them
    pub fn my_box_keys(&self, c: &Client) -> Result<std::collections::BTreeSet<[u8; 32]>, String> {
        let places: Vec<u64> = commonty_storage::mine::list_boxes(c, &slots(c)?)?.into_iter().filter_map(|b| b.place).collect();
        Ok(c.cat.boxes.iter().filter(|b| places.contains(&b.place)).filter_map(|b| parse_spec(&b.path)).map(|(k, _)| k).collect())
    }

    /// Boxes taken off the account that answer and still keep its files, for
    /// the Hardware tab alone: they are not the account's any more. One that
    /// is off cannot hand its files on: repair rebuilds them
    pub fn leaving_boxes(&self) -> Result<Vec<BoxView>, String> {
        let boxes = self.with_client(|c| mine::leaving(c, &slots(c)?))?;
        Ok(boxes.into_iter().map(|b| BoxView { leaving: true, ..self.shown(b) }).filter(|b| b.up).collect())
    }

    /// A box onto this account by the name its screen shows (`box-7f3a`),
    /// named after it until renamed. Which boxes of the fleet are no one's
    /// cannot be known here: the records are sealed and no one else can tell
    /// whose a box is (accounts.md, Privacy), so the box is named, not picked.
    /// It shows as away until this device reaches it
    pub fn add_box(&self, id: &str) -> Result<BoxView, String> {
        // a declared account owns no box: admins' checks refuse its record too
        if self.declared().is_some() {
            return Err("a test account cannot add boxes".into());
        }
        let id = id.trim().to_ascii_lowercase();
        let b = self.with_client_home(|c| mine::add_box(c, &slots(c)?, &id, &id))?;
        crate::hooks::boxes_changed();
        Ok(self.shown(b))
    }

    pub fn rename_box(&self, id: &str, name: &str) -> Result<BoxView, String> {
        let b = self.with_client_home(|c| mine::rename_box(c, &slots(c)?, id, name))?;
        Ok(self.shown(b))
    }

    /// Off the account at once and out of placement; drained at each sync
    /// (`settle`)
    pub fn remove_box(&self, id: &str) -> Result<(), String> {
        crate::hooks::boxes_changed();
        let r = self.with_client_mut(|c| mine::remove_box(c, &slots(c)?, id));
        crate::hooks::boxes_changed();
        // said at once, not at the next sync: the box is refused from then
        if r.is_ok() {
            let boxes = self.with_client(|c| Ok(seen(c)))?;
            crate::hooks::boxes_known(self, &boxes);
        }
        r
    }

    pub fn storage_usage(&self) -> Result<Usage, String> {
        self.with_client(|c| {
            let boxes = mine::list_boxes(c, &slots(c)?)?;
            let limit = match self.declared() {
                Some(d) => d.storage,
                None => usage::limit(GRANTED, mine::contributed(c, &boxes)),
            };
            Ok(Usage { used: c.stored_bytes(), limit })
        })
    }
}

/// Every box this account's catalog holds that is reached by a key, removed
/// ones marked (the catalog only grows: removed boxes are `drained`)
pub fn seen(c: &Client) -> Vec<BoxSeen> {
    let changed = commonty_storage::mine::places_changed(c);
    let mut out: std::collections::BTreeMap<[u8; 32], BoxSeen> = Default::default();
    for b in &c.cat.boxes {
        let Some((key, _)) = parse_spec(&b.path) else { continue };
        let (mut at, removed) = changed.get(&b.place).copied().unwrap_or_default();
        let drained = c.drained.get(&b.place);
        if let Some(d) = drained {
            at = at.max(*d);
        }
        let now = BoxSeen { key, at, removed: removed || drained.is_some() };
        let one = out.entry(key).or_insert(now);
        if (now.at, now.removed) > (one.at, one.removed) {
            *one = now;
        }
    }
    out.into_values().collect()
}

/// Boxes taken off the account, settled at a sync: their pieces moved off as
/// far as they can be now
pub fn settle(c: &mut Client) {
    crate::hooks::boxes_changed();
    let Ok(s) = slots(c) else { return };
    match mine::settle(c, &s) {
        Ok(d) if d.waiting + d.no_room > 0 => eprintln!(
            "removed boxes: {} piece(s) moved, {} waiting for their box, {} with no room elsewhere",
            d.moved, d.waiting, d.no_room
        ),
        Ok(_) => {}
        Err(e) => eprintln!("removed boxes, not settled: {e}"),
    }
}

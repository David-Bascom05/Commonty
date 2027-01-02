//! What Photos does by itself, on or off (photos.md, Settings of Photos; the
//! record is the store's switches.rs). Whatever works by itself asks `on`
//! before it does. Off, on whichever device, is told to this one by a sync:
//! what had been worked out here is deleted (`WORK`), and on again makes it anew.
use crate::photos::Store;
use commonty_app_device::device::Device;
use commonty_photos_store::switches::{self, SWITCHES};
use serde_json::{json, Value};

/// A switch, and what deletes all that was worked out for it on this device
/// and in storage. Called whenever it is found off, so more than once.
type Work = (&'static str, fn(&Device) -> Result<(), String>);
const WORK: &[Work] = &[("memories", crate::photos_memories::forget), ("similar", crate::photos_similar::off), (crate::photos_people::KEY, crate::photos_people::forget), (crate::photos_words::KEY, crate::photos_words::forget), (crate::photos_by_look::KEY, crate::photos_by_look::forget)];

/// Whether the person wants it. Not while that cannot be read.
pub fn on(device: &Device, key: &str) -> bool {
    switches::read(&Store(device)).inspect_err(|e| eprintln!("photos: switches not read: {e}")).is_ok_and(|s| s.on(key))
}

/// What is off leaves nothing behind.
pub fn tidy(device: &Device) { tidy_of(device, WORK) }
fn tidy_of(device: &Device, work: &[Work]) {
    if work.is_empty() { return; }
    let now = match switches::read(&Store(device)) { Ok(s) => s, Err(e) => { eprintln!("photos: switches not read: {e}"); return; } };
    for (key, forget) in work.iter().filter(|(key, _)| !now.on(key)) {
        if let Err(e) = forget(device) { eprintln!("photos: what {key} worked out is not all deleted: {e}"); }
    }
}

/// The page's lines, and one of them set.
pub fn ask(device: &Device, action: &Value) -> Result<Value, String> {
    let b = Store(device);
    if action["do"] == "switch" {
        let (key, to) = (action["key"].as_str().ok_or("say which switch")?, action["on"].as_bool().ok_or("say on or off")?);
        switches::set(&b, key, to, commonty_app_device::device::now() as i64)?;
        tidy(device);
    }
    let now = switches::read(&b)?;
    Ok(json!(SWITCHES.iter().filter(|s| s.built).map(|s| json!({ "key": s.key, "name": s.name, "of": s.of, "on": now.own(s.key) })).collect::<Vec<_>>()))
}

// on the test device, which is unix-only
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::e2e_filing::two;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    static FORGOT: AtomicUsize = AtomicUsize::new(0);
    fn forget(_: &Device) -> Result<(), String> { FORGOT.fetch_add(1, Ordering::SeqCst); Ok(()) }

    #[test]
    fn photos_a_switch_turned_off_holds_on_the_other_device_and_its_work_is_deleted_there() {
        let t = two();
        let work: &[Work] = &[("looks", forget), ("trips", forget)];
        tidy_of(&t.other, work);
        assert_eq!(FORGOT.load(Ordering::SeqCst), 0, "nothing of what is on goes");
        ask(&t.laptop, &json!({ "do": "switch", "key": "memories", "on": false })).unwrap();
        assert!(!on(&t.laptop, "memories") && !on(&t.laptop, "trips") && on(&t.laptop, "looks"));
        let began = Instant::now();
        while on(&t.other, "trips") {
            assert!(began.elapsed() < Duration::from_secs(40), "the other device never heard");
            t.other.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
            std::thread::sleep(Duration::from_millis(100));
        }
        tidy_of(&t.other, work);
        assert_eq!(FORGOT.load(Ordering::SeqCst), 1, "Trips' alone, gone with Memories");
        assert!(ask(&t.laptop, &json!({ "do": "switch", "key": "nothing", "on": false })).is_err());
        assert!(ask(&t.laptop, &json!({ "do": "switch", "key": "looks" })).is_err());
        // locked, it says nothing and does nothing
        t.other.lock(commonty_app_core::lock::Why::Asked);
        assert!(!on(&t.other, "looks"));
    }
}

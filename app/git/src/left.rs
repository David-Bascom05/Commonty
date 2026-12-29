//! What a device that left the account had signed of this account's
//! repositories (docs/design/storage.md): after a sync, behind everything a
//! person does, each device looks once at the records of one that left and
//! writes down which stay.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_git::left_out::Judged;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

// looked at again while a box is away or a question is open
const AGAIN: Duration = Duration::from_secs(3600);

// the last look, until a lock
#[derive(Default)]
struct Look {
    // when, and at which devices
    last: Option<(Instant, Vec<[u8; 32]>)>,
    // those with something to ask about
    asks: Vec<Judged>,
    // when the boxes were last told in the clear what stays
    told: Option<Instant>,
}
impl OfSitting for Look {
    const APP: &'static str = "git";
}

pub fn look(device: &Device) {
    if let Err(e) = looked(device) {
        eprintln!("git: what a device that left had signed was not written down: {e}");
    }
}

/// What was private is public now, or named anew: what stays there is said in
/// the clear at the next sync
pub fn again(device: &Device) {
    if let Some(s) = device.this_sitting() {
        s.memory(|l: &mut Look| l.told = None);
    }
}

// for the boxes and other people's apps, once an hour and after a change
fn tell_public(device: &Device, c: &commonty_storage::client::Client) {
    let due = device.this_sitting().and_then(|s| {
        s.memory(|l: &mut Look| {
            let due = l.told.is_none_or(|t| t.elapsed() >= AGAIN);
            if due {
                l.told = Some(Instant::now());
            }
            due
        })
    });
    if due == Some(true) {
        if let Err(e) = commonty_git::left_public::publish(c) {
            eprintln!("git: what stays of a device that left was not said in the clear: {e}");
        }
    }
}

fn looked(device: &Device) -> Result<(), String> {
    let c = device.read_copy()?;
    tell_public(device, &c);
    let waiting = c.left_waiting("git").map_err(|e| e.to_string())?;
    if waiting.is_empty() {
        return Ok(());
    }
    let who: Vec<[u8; 32]> = waiting.iter().map(|w| w.device).collect();
    let Some(sitting) = device.this_sitting() else { return Ok(()) };
    let due = sitting.memory(|l: &mut Look| {
        let due = l.last.as_ref().is_none_or(|(at, of)| *of != who || at.elapsed() >= AGAIN);
        if due {
            *l = Look { last: Some((Instant::now(), who)), asks: Vec::new(), told: None };
        }
        due
    });
    if due != Some(true) {
        return Ok(());
    }
    let had = kept(&device.dir.join("git").join("kept"))?;
    let judged = commonty_git::left_out::judge(&*c, &waiting, &|id| had.contains(&hex::encode(id)));
    device.with_client_mut(|c| commonty_git::left_out::write_down(c, &judged))?;
    again(device);
    let asks: Vec<Judged> = judged.into_iter().filter(|j| !j.ask.is_empty()).collect();
    let any = !asks.is_empty();
    sitting.memory(|l: &mut Look| l.asks = asks);
    if any {
        device.tell_page("git");
    }
    Ok(())
}

/// What is asked about, each by what it is; with an answer, that done first.
/// What the person leaves out stays stored and is not asked about here again
pub fn answer(device: &Device, keep: Option<bool>) -> Result<Value, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    let Some(keep) = keep else {
        let mut what = sitting.memory(|l: &mut Look| l.asks.iter().flat_map(|j| j.ask.values().cloned()).collect::<Vec<_>>()).ok_or("locked")?;
        what.sort();
        return Ok(json!({ "asks": what }));
    };
    let asks = sitting.memory(|l: &mut Look| std::mem::take(&mut l.asks)).ok_or("locked")?;
    let done = device.with_client_mut(|c| {
        for j in &asks {
            if keep {
                c.keep_left(j.waited.device, &j.ask.keys().copied().collect()).map_err(|e| e.to_string())?;
            }
            if j.whole {
                c.left_done(&j.waited, "git").map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    });
    if let Err(e) = done {
        // asked again
        sitting.memory(|l: &mut Look| l.asks = asks);
        return Err(e);
    }
    device.sync_behind();
    Ok(json!({ "asks": [] }))
}

// the records this device kept as it saw them, by their hashes
fn kept(dir: &Path) -> Result<BTreeSet<String>, String> {
    let names = |d: &Path| -> Result<Vec<String>, String> {
        match std::fs::read_dir(d) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            found => found.and_then(|l| l.map(|f| Ok(f?.file_name().to_string_lossy().into_owned())).collect()).map_err(|e| e.to_string()),
        }
    };
    let mut out = BTreeSet::new();
    for repo in names(dir)? {
        for of in ["tips", "meta"] {
            out.extend(names(&dir.join(repo.as_str()).join("records").join(of))?);
        }
    }
    Ok(out)
}

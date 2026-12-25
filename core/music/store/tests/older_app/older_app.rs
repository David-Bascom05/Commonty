//! The released app's device, driven from outside, one step a run:
//!   older_app <folder> <box> set-up | approve <code> | use | look | delete <file>
//! Each run is a start of the app: its services registered as main does, its
//! folder opened, its PIN given. Prints what it holds as JSON.
use commonty_app_core::lock::Why;
use commonty_app_device::device::{Device, STORAGE};
use commonty_app_device::testing::{again, alone, PIN};
use serde_json::{json, Value};
use std::path::Path;

fn text<T>(r: Result<T, impl ToString>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

fn sync(d: &Device) {
    // the app's own sync with its hooks, and once more by the client, whose errors are shown
    if let Some(r) = d.sync_now() { r.unwrap(); }
    d.with_client_mut(|c| text(c.sync().map(drop))).unwrap();
}

// what Files lists, and every file of Music's with its version and bytes
fn holds(d: &Device) -> Value {
    let files: Vec<String> = d.things().unwrap().into_iter().map(|t| t.name).collect();
    let music = d.with_client(|c| {
        c.list().into_iter().filter(|l| l.name.starts_with("music/")).map(|l| {
            Ok((l.name.clone(), json!({ "version": commonty_storage::client::show_version(&l.version), "heads": c.heads_of(&l.path).len(), "text": String::from_utf8(text(c.get(&l.name))?).unwrap() })))
        }).collect::<Result<serde_json::Map<_, _>, String>>()
    }).unwrap();
    json!({ "files": files, "music": music })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dir, at) = (Path::new(&args[0]), Path::new(&args[1]));
    commonty_app_photos::register();
    commonty_app_mail::register();
    commonty_app_movies::register();
    commonty_app_pages::register();
    commonty_app_computers::register();
    commonty_app_passwords::register();
    commonty_app_git::register();
    commonty_app_games::register();
    commonty_app_updater::register();
    let first = args[2] == "set-up";
    let d = if first { alone(dir) } else { again(dir) };
    d.unlock(Some(PIN)).unwrap();
    match args[2].as_str() {
        "set-up" => {
            assert!(dir.join(STORAGE).is_dir());
            let place = d.with_client_mut(|c| {
                let place = text(c.add_box(at, "r", "h", "box"))?;
                text(c.put("notes.txt", b"one"))?;
                text(c.put("trips/plan.txt", b"north"))?;
                text(c.save())?;
                Ok(place)
            }).unwrap();
            sync(&d);
            println!("{}", json!({ "place": place.to_string(), "holds": holds(&d) }));
        }
        "approve" => {
            d.with_client_mut(|c| text(c.approve(&args[3]).map(drop))).unwrap();
            sync(&d);
            println!("{}", holds(&d));
        }
        "look" => {
            sync(&d);
            println!("{}", holds(&d));
        }
        "use" => {
            sync(&d);
            // the person's own work, and everything the app does to storage by itself
            d.with_client_mut(|c| {
                text(c.put("notes.txt", b"two"))?;
                if c.resolve("trips/plan.txt").is_ok() { text(c.delete("trips/plan.txt"))?; }
                text(c.save())
            }).unwrap();
            sync(&d);
            // nothing but the newest version of a file is to be kept
            d.with_client_mut(|c| text(c.set_keep("", commonty_storage_core::history::Policy::KeepFor { secs: 0 }))).unwrap();
            let mut cleaned = Vec::new();
            for days in [0u64, 40, 80, 400] {
                let g = d.with_client_mut(|c| {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
                    c.clock = Some(now + days * 86_400);
                    let thinned = text(c.thin_history())?;
                    text(c.save())?;
                    text(c.sync())?;
                    text(c.repair(false))?;
                    c.clean_strays();
                    let g = text(c.gc())?;
                    text(c.sync())?;
                    c.clock = None;
                    Ok(json!({ "days": days, "thinned": thinned, "repacked": g.repacked, "condemned": g.condemned, "deleted": g.deleted }))
                }).unwrap();
                cleaned.push(g);
            }
            d.lock(Why::Asked);
            d.unlock(Some(PIN)).unwrap();
            sync(&d);
            let mut h = holds(&d);
            h["cleaned"] = json!(cleaned);
            println!("{h}");
        }
        // by hand in Files, as the app's Delete does it
        "delete" => {
            d.with_client_mut(|c| { text(c.delete(&args[3]))?; text(c.save()) }).unwrap();
            sync(&d);
            println!("{}", holds(&d));
        }
        other => panic!("{other}?"),
    }
}

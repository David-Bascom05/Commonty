//! Projects (app/projects) among the app's other parts: a CSV or an export
//! saved through the system's own dialog, and the pages, files and photos an
//! issue or a project links to
use commonty_app_device::device::{persons_files, Device};
use commonty_app_git::prelude::*;
use commonty_app_pages::PagesExt;
use commonty_app_projects::{Repository, Thing};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The person's own pages, files and photos, as Projects links to them: a
/// page and a photo by its id, a file by its first version (`lasting`),
/// which leads to the file wherever it is moved and whatever it is called
pub struct Beside;

// of one kind, what a picker shows at once
const OFFERED: usize = 50;

type Titles = Vec<(Thing, String)>;

// every page, by its title
fn pages(d: &Device) -> Result<Titles, String> {
    let got = d.pages(&json!({ "do": "titles" }))?;
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    Ok(got["pages"].as_array().into_iter().flatten().map(|p| (("page", text(&p["id"])), Some(text(&p["title"])).filter(|t| !t.is_empty()).unwrap_or_else(|| "Untitled".into()))).collect())
}

// photos where the person has any: neither hidden nor in Trash, the newest first
fn photos(d: &Device, holds: impl Fn(&str, &str) -> bool, most: usize) -> Result<Titles, String> {
    if !commonty_app_photos::photos::used_here(d) {
        return Ok(vec![]);
    }
    let lib = commonty_app_photos::photos::library_of(d)?.read();
    let mut found: Vec<_> = lib.library().items.iter().filter(|(_, i)| !i.hidden && i.trashed.is_none())
        .map(|(id, i)| (i.taken, id, i.caption.as_deref().filter(|c| !c.is_empty()).unwrap_or(&i.name)))
        .filter(|(_, id, name)| holds(id, name))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    Ok(found.into_iter().take(most).map(|(_, id, name)| (("photo", id.clone()), name.to_string())).collect())
}

// one app that cannot be read now leaves the others' titles
fn or_none(what: &str, got: Result<Titles, String>) -> Titles {
    got.unwrap_or_else(|e| {
        eprintln!("projects: {what}: {e}");
        vec![]
    })
}

impl commonty_app_projects::Beside for Beside {
    fn titles(&self, d: &Device, of: &BTreeSet<Thing>) -> Result<BTreeMap<Thing, String>, String> {
        let any = |kind: &str| of.iter().any(|t| t.0 == kind);
        let mut out = BTreeMap::new();
        if any("page") {
            out.extend(pages(d)?.into_iter().filter(|(t, _)| of.contains(t)));
        }
        if any("file") {
            let ids: BTreeMap<_, _> = of.iter().filter(|t| t.0 == "file").filter_map(|t| Some((commonty_storage::client::parse_version(&t.1)?, t))).collect();
            let c = d.read_copy()?;
            let names: BTreeMap<_, _> = persons_files(&c).into_iter().map(|l| (l.version, l.name)).collect();
            for (id, now) in c.now_of(&ids.keys().copied().collect()) {
                if let Some(name) = names.get(&now) {
                    out.insert(ids[&id].clone(), name.clone());
                }
            }
        }
        if any("photo") {
            out.extend(photos(d, |id, _| of.contains(&("photo", id.to_string())), usize::MAX)?);
        }
        Ok(out)
    }

    fn offer(&self, d: &Device, text: &str) -> Result<Titles, String> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let holds = |name: &str| {
            let name = name.to_lowercase();
            words.iter().all(|w| name.contains(w))
        };
        let mut out: Titles = or_none("pages", pages(d)).into_iter().filter(|(_, t)| holds(t)).take(OFFERED).collect();
        // the files changed last first, a copy a conflict made not among them
        let mut files: Vec<_> = persons_files(&*d.read_copy()?).into_iter().filter(|l| !l.conflict && holds(&l.name)).collect();
        files.sort_by(|a, b| b.time.cmp(&a.time).then(a.name.cmp(&b.name)));
        out.extend(files.into_iter().take(OFFERED).map(|l| (("file", commonty_storage::client::show_version(&l.version)), l.name)));
        out.extend(or_none("photos", photos(d, |_, name| holds(name), OFFERED)));
        Ok(out)
    }

    // a file by its first version, which stands for it: it was sent before any
    // other, and one not on a box yet may lose its number to another file (the
    // storage folder put back from an older copy). Only one that leads to this
    // file as it is now, and none from before a deletion
    fn lasting(&self, d: &Device, of: &Thing) -> Result<String, String> {
        let Some(id) = commonty_storage::client::parse_version(&of.1).filter(|_| of.0 == "file") else { return Ok(of.1.clone()) };
        let c = d.read_copy()?;
        let all = c.every_version();
        let by_id: BTreeMap<_, _> = all.iter().map(|v| (v.id, v)).collect();
        let (mut line, mut at) = (vec![], Some(id));
        while let Some(v) = at.and_then(|v| by_id.get(&v)).filter(|v| !v.deleted && !line.contains(&v.id)) {
            line.push(v.id);
            at = v.parent;
        }
        let now = c.now_of(&line.iter().copied().collect());
        let first = line.iter().rev().find(|v| now.contains_key(v) && now.get(v) == now.get(&id));
        Ok(commonty_storage::client::show_version(first.unwrap_or(&id)))
    }

    // the person's own: a shared space's have no pull requests or issues yet
    fn repositories(&self, d: &Device, ids: &BTreeSet<String>) -> Result<Vec<Repository>, String> {
        let got = d.git_in(None, commonty_git::app::Action::Records { ids: ids.iter().cloned().collect() })?;
        serde_json::from_value(got).map_err(|e| format!("Git's records: {e}"))
    }

    fn identify(&self, d: &Device, name: &str) -> Result<String, String> {
        let repo = name.split_once('/').map_or(name, |n| n.1).to_string();
        let got = d.git_in(None, commonty_git::app::Action::Identify { repo })?;
        got["id"].as_str().map(String::from).ok_or_else(|| "this repository has no id".into())
    }
}

/// A file an action made (a CSV's text, or an export's base64): its name
/// and bytes
pub fn file_of(ans: &Value) -> Result<(String, Vec<u8>), String> {
    let name = ans["name"].as_str().ok_or("nothing to save")?;
    let name: String = name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '-' } else { c }).collect();
    if let Some(t) = ans["text"].as_str() {
        return Ok((name, t.as_bytes().to_vec()));
    }
    let b = ans["base64"].as_str().and_then(commonty_projects::zip::unb64).ok_or("nothing to save")?;
    Ok((name, b))
}

/// Saved where the person picks, in the system's dialog
pub fn save(app: &tauri::AppHandle, device: &Device, inner: &Value) -> Result<Value, String> {
    let ans = commonty_app_projects::handle(device, inner)?;
    let (name, bytes) = file_of(&ans)?;
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let Some(place) = app.dialog().file().set_title("Save").set_file_name(&name).blocking_save_file() else {
            return Ok(json!({ "saved": false }));
        };
        let path = place.into_path().map_err(|e| format!("saving here is not built on this system: {e}"))?;
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "android")]
    {
        let _ = app;
        let mime = if name.ends_with(".zip") { "application/zip" } else { "text/csv" };
        match crate::android::save(&name, mime, &bytes) {
            Ok(()) => {}
            Err(e) if e == "not saved" => return Ok(json!({ "saved": false })),
            Err(e) => return Err(e),
        }
    }
    Ok(json!({ "saved": true, "name": name }))
}

// they stand on the test device, which is unix-only
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_app_device::testing::{again, alone, hold_client, PIN};
    use commonty_app_photos::prelude::*;
    use commonty_app_projects::Beside as _;

    #[test]
    fn a_page_a_file_and_a_photo_are_offered_and_found_again() {
        crate::services::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let page = |title: &str| {
            let id = d.pages(&json!({ "do": "add_page" })).unwrap()["id"].as_str().unwrap().to_string();
            d.pages(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
            id
        };
        let (spec, _) = (page("Gate spec"), page(""));
        let file = |c: &mut commonty_storage::Client, name: &str| c.put(name, b"1,2").map(drop).map_err(|e| e.to_string());
        d.with_client_mut(|c| {
            file(c, "Docs/gate timings.csv")?;
            // an app's own is not the person's file
            file(c, ".commonty/projects/teams/gate")
        }).unwrap();
        let offered = |text: &str| Beside.offer(&d, text).unwrap();
        let of = |text: &str| offered(text).into_iter().map(|(t, n)| (t.0, n)).collect::<Vec<_>>();
        assert_eq!(of("gate"), [("page", "Gate spec".to_string()), ("file", "Docs/gate timings.csv".into())]);
        assert_eq!(of("SPEC gate"), [("page", "Gate spec".to_string())]);
        assert!(of("").contains(&("page", "Untitled".into())));

        let add = |name: &str, shade: u8| {
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&image::RgbImage::from_pixel(64, 48, image::Rgb([shade, 140, 60]))).unwrap();
            let added = d.photos_add(vec![(name.into(), jpeg, 1_700_000_000)]).unwrap();
            (("photo", added[0]["id"].as_str().unwrap_or_else(|| panic!("{added}")).to_string()), name.to_string())
        };
        let photo = add("hinge.jpg", 90);
        assert_eq!(offered("hinge"), std::slice::from_ref(&photo));
        let photo = photo.0;
        // linked at once, also when a sync takes the storage just then
        let latch = add("latch.jpg", 200);
        let sync = hold_client(&d);
        assert_eq!(offered("latch"), std::slice::from_ref(&latch));
        assert_eq!(Beside.titles(&d, &[latch.0.clone()].into()).unwrap(), [latch].into());
        drop(sync);

        let file = offered("timings").remove(0).0;
        let all: BTreeSet<Thing> = [("page", spec.clone()), file.clone(), photo.clone(), ("page", "0".repeat(32)), ("file", "ff:9".into()), ("file", "no version".into())].into();
        let titles = || Beside.titles(&d, &all).unwrap().into_values().collect::<BTreeSet<_>>();
        assert_eq!(titles(), ["Gate spec", "Docs/gate timings.csv", "hinge.jpg"].map(String::from).into());
        // called something else: the same page and file
        d.pages(&json!({ "do": "edit", "page": spec, "edits": [{ "do": "set_title", "title": "Gate plan" }] })).unwrap();
        d.with_client_mut(|c| c.rename("Docs/gate timings.csv", "Old/times.csv").map(drop).map_err(|e| e.to_string())).unwrap();
        // a hidden photo is neither named nor offered
        d.photos(&json!({ "do": "hide", "id": photo.1, "on": true })).unwrap();
        assert_eq!(titles(), ["Gate plan", "Old/times.csv"].map(String::from).into());
        assert!(offered("hinge").is_empty());
        d.pages(&json!({ "do": "delete_page", "page": spec })).unwrap();
        assert_eq!(titles(), ["Old/times.csv".to_string()].into());
    }

    // a file changed with no connection and linked before the change is sent:
    // the storage folder is put back from before it, and the number the change
    // had goes to another file
    #[test]
    fn a_link_leads_to_its_file_when_the_change_it_was_made_at_has_lost_its_number() {
        fn copied(from: &std::path::Path, to: &std::path::Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap().flatten() {
                let to = to.join(e.file_name());
                if e.path().is_dir() { copied(&e.path(), &to) } else { std::fs::copy(e.path(), to).map(drop).unwrap() }
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("app");
        let put = |d: &Device, name: &str, bytes: &[u8]| d.with_client_mut(|c| c.put(name, bytes).map_err(|e| e.to_string())).unwrap();
        let d = alone(&dir);
        d.unlock(Some(PIN)).unwrap();
        put(&d, "Docs/plan.txt", b"one");
        let (storage, older) = (d.storage_dir(), tmp.path().join("older"));
        d.lock(commonty_app_core::lock::Why::Asked);
        drop(d);
        copied(&storage, &older);
        let d = again(&dir);
        d.unlock(Some(PIN)).unwrap();
        let change = put(&d, "Docs/plan.txt", b"two");
        let offered = Beside.offer(&d, "plan").unwrap().remove(0).0;
        let link: Thing = ("file", Beside.lasting(&d, &offered).unwrap());
        let of = |d: &Device, t: &Thing| Beside.titles(d, &[t.clone()].into()).unwrap().remove(t);
        assert_eq!(of(&d, &link).as_deref(), Some("Docs/plan.txt"));
        d.lock(commonty_app_core::lock::Why::Asked);
        drop(d);
        std::fs::rename(&storage, tmp.path().join("newer")).unwrap();
        std::fs::rename(&older, &storage).unwrap();
        let d = again(&dir);
        d.unlock(Some(PIN)).unwrap();
        assert_eq!(put(&d, "Docs/other.txt", b"three"), change, "the number is given again");
        assert_eq!(of(&d, &link).as_deref(), Some("Docs/plan.txt"));
    }

    // two files of one history: each link leads to its own
    #[test]
    fn a_link_never_leads_to_another_file_of_the_same_beginning() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        d.with_client_mut(|c| {
            let e = |e: commonty_storage::Error| e.to_string();
            let first = c.put("a.txt", b"one").map_err(e)?;
            c.put("a.txt", b"two").map_err(e)?;
            // written on the first one elsewhere, and given a name of its own
            c.put_on("a.txt", b"other", Some(first)).map_err(e)?;
            let copy = c.list().into_iter().find(|l| l.conflict).unwrap().name;
            c.rename(&copy, "b.txt").map_err(e)?;
            // and one deleted, with another written under its name
            c.put("c.txt", b"old").map_err(e)?;
            c.delete("c.txt").map_err(e)?;
            c.put("c.txt", b"new").map(drop).map_err(e)
        }).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            let offered = Beside.offer(&d, name).unwrap().remove(0).0;
            let link: Thing = ("file", Beside.lasting(&d, &offered).unwrap());
            assert_eq!(Beside.titles(&d, &[link.clone()].into()).unwrap()[&link], name);
        }
    }

    // as Git writes them (app/git/src/e2e_git.rs, another_app_reads…)
    #[test]
    fn gits_records_are_read_as_git_writes_them() {
        let got: Vec<Repository> = serde_json::from_value(json!([
            { "id": null, "repo": "shed", "name": "david/shed", "defaultBranch": "main" },
            { "id": "ab", "repo": "garden", "name": "david/garden", "defaultBranch": "main", "held": {
                "branches": ["eng-7-beans", "main"], "issues": [{ "number": 2, "title": "Slugs", "open": true }],
                "pulls": [{ "number": 1, "title": "Beans", "text": "Fixes ENG-7", "state": "review", "base": "main", "branch": "eng-7-beans", "checks": "", "messages": ["Where the beans go"] }] } },
        ])).unwrap();
        assert_eq!((got[0].id.as_deref(), got[0].held.is_none()), (None, true));
        let held = got[1].held.as_ref().unwrap();
        assert_eq!((held.pulls[0].state, held.issues[0].number), (commonty_projects::links::PullState::Review, 2));
    }
}

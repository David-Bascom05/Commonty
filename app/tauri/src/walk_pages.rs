//! The walk's Pages (docs/design/pages.md): the pages command's own rules
//! (app-core's `Pages`, in memory) over a made-up world: a few pages, a
//! database, a page in a shared space. Storage is not here: the walk is the
//! window's own screens. A few walk-only actions say what the window sent
//! (`walk_sent`), write as another device (`walk_other`) and make the sidebar's "could not be taken" notice appear
use crate::page_export::{self, Export};
use commonty_app_pages::pages::{file_path, Pages};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

// a made-up account's key, as long as a real one, and whose it is
fn key_of(name: &str) -> String { format!("{:0<64}", hex::encode(name)) }
fn named(key: &str) -> Option<String> { ["lingyun", "ravi"].into_iter().find(|n| key_of(n) == key).map(String::from) }

static LOST: AtomicBool = AtomicBool::new(false);
static PROBLEMS: AtomicBool = AtomicBool::new(false);
static HERE: AtomicBool = AtomicBool::new(false);
static READS: AtomicBool = AtomicBool::new(false);
static FULL: AtomicBool = AtomicBool::new(false);
// the one page shared with people here, and them: (name, rung)
type With = (String, Vec<(String, String)>);
static WITH: Mutex<Option<With>> = Mutex::new(None);
static UNREAD: Mutex<Value> = Mutex::new(Value::Null);
static WORLD: Mutex<Option<Pages>> = Mutex::new(None);
// what the window sent to edit: (page, how many edits, their kinds), in order
static SENT: Mutex<Vec<Value>> = Mutex::new(Vec::new());

// what the next export does, and what was opened of the last
static EXPORT: Mutex<Value> = Mutex::new(Value::Null);
static OPENED: Mutex<Value> = Mutex::new(Value::Null);
static PLACES: Mutex<Option<Export>> = Mutex::new(None);
fn places<R>(f: impl FnOnce(&mut Export) -> R) -> R { f(PLACES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default()) }

/// The walk-world settings Pages reads: `pagesReads` (the space's pages may only be read) and
/// `pagesHere` (what is written in them does not go out) and
/// `pagesProblems` (Pages is on Home
/// as every app is: `pages` in the world is no switch)
pub fn set(world: &Value) {
    if let Some(on) = world["pagesProblems"].as_bool() {
        PROBLEMS.store(on, Ordering::SeqCst);
    }
    if let Some(on) = world["pagesHere"].as_bool() { HERE.store(on, Ordering::SeqCst); }
    if let Some(on) = world["pagesReads"].as_bool() { READS.store(on, Ordering::SeqCst); }
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_default().to_string()
}

// the made-up world: `spaces` is the walk's own answer to the spaces list
fn seed(spaces: &Value) -> Pages {
    let mut p = Pages::new([7; 32]);
    let family = spaces["spaces"].as_array().into_iter().flatten()
        .find(|s| s["title"] == "ourfamily").and_then(|s| s["id"].as_str().map(String::from));
    if let Some(f) = &family {
        p.set_spaces(vec![(f.clone(), "ourfamily".into())]);
    }
    let mut run = |a: Value| p.handle(&a).expect("the walk's Pages world");
    let welcome = id(&run(json!({ "do": "add_page", "section": "private" })));
    let block = run(json!({ "do": "read", "page": welcome }))["blocks"][0]["id"].as_str().unwrap().to_string();
    run(json!({ "do": "edit", "page": welcome, "edits": [
        { "do": "set_title", "title": "Welcome" },
        { "do": "set_text", "block": block, "text": "Hello" }, { "do": "set_type", "block": block, "type": "h2" },
        { "do": "add_block", "after": block, "new": "w2", "type": "text" }, { "do": "set_text", "block": "w2", "text": "First line" },
        { "do": "add_block", "after": "w2", "new": "w4", "type": "text" }, { "do": "set_text", "block": "w4", "text": "Scratch" },
        { "do": "add_block", "after": "w4", "new": "w3", "type": "todo" }, { "do": "set_text", "block": "w3", "text": "Do it" },
    ] }));
    let child = id(&run(json!({ "do": "add_page", "section": "private", "parent": welcome })));
    run(json!({ "do": "edit", "page": child, "edits": [{ "do": "set_title", "title": "Reno plan" }] }));
    // a database with two rows, one dated today
    let db = id(&run(json!({ "do": "add_page", "section": "private", "kind": "database" })));
    run(json!({ "do": "edit", "page": db, "edits": [{ "do": "set_title", "title": "Costs" }] }));
    let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64 / 86_400 * 86_400_000);
    run(json!({ "do": "db_edit", "page": db, "edits": [
        { "do": "add_column", "column": "due", "def": { "name": "Due", "type": "date" } },
        { "do": "add_column", "column": "cost", "def": { "name": "Cost", "type": "number" } },
        { "do": "add_column", "column": "dbl", "def": { "name": "Double", "type": "formula", "formula": "prop(\"cost\") * 2" } },
        { "do": "add_column", "column": "st", "def": { "name": "Status", "type": "select", "options": ["todo", "done"] } },
        { "do": "add_row", "row": "r1" }, { "do": "set_cell", "row": "r1", "prop": "name", "value": "Tiles" },
        { "do": "set_cell", "row": "r1", "prop": "cost", "value": 300 }, { "do": "set_cell", "row": "r1", "prop": "st", "value": "todo" },
        { "do": "set_cell", "row": "r1", "prop": "due", "value": { "date": today } },
        { "do": "add_row", "row": "r2" }, { "do": "set_cell", "row": "r2", "prop": "name", "value": "Paint" },
        { "do": "set_cell", "row": "r2", "prop": "cost", "value": 40 }, { "do": "set_cell", "row": "r2", "prop": "st", "value": "done" },
    ] }));
    // a page in the family's space, which the person's own pages are not in
    if let Some(f) = family {
        let trip = id(&run(json!({ "do": "add_page", "section": f })));
        run(json!({ "do": "edit", "page": trip, "edits": [{ "do": "set_title", "title": "Family trip" }] }));
    }
    p
}

/// An export in the walk, as commands.rs has it: the same dialog, the same file
pub fn export(app: &tauri::AppHandle, action: &Value, spaces: impl FnOnce() -> Value) -> Result<Value, String> {
    let how = EXPORT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let dir = std::env::temp_dir().join("walk-exports").join(how["to"].as_str().unwrap_or("here"));
    let whole = action["all"] == true;
    let made = if whole { json!({ "name": commonty_app_pages::whole::NAME }) } else { pages(action, spaces)? };
    if action["do"] == "export_place" {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = made["name"].as_str().ok_or("no name")?;
        #[cfg(target_os = "linux")]
        let place = {
            crate::walk_dialog::answer((how["to"] != "cancel").then_some(dir), "PagesExportDialog");
            page_export::ask(app, name, places(|e| e.folder()))?
        };
        // (nobody presses anything in another system's dialog here)
        #[cfg(not(target_os = "linux"))]
        let place = { let _ = app; (how["to"] != "cancel").then(|| dir.join(name)) };
        return Ok(places(|e| e.choose(place)));
    }
    std::thread::sleep(std::time::Duration::from_millis(how["wait"].as_u64().unwrap_or(0)));
    if how["to"] == "gone" { std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?; }
    let place = places(|e| e.take(&action["at"]))?;
    let said = if whole {
        page_export::fill(&place, |f| commonty_app_pages::whole::write(&|a| pages(a, || json!({})),
            &|name, to| { let had = FILES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|f| f.get(name)).cloned(); to.write_all(&had.ok_or("no box answered")?).map_err(|e| e.to_string()) },
            action["format"].as_str().unwrap_or_default(), f))?
    } else {
        page_export::write(&place, &commonty_app_pages::exported(&made)?.1)?;
        json!({})
    };
    Ok(places(|e| page_export::with(e.wrote(place), said)))
}

// what is in the files put into a page here, by their names
static FILES: Mutex<Option<std::collections::HashMap<String, Vec<u8>>>> = Mutex::new(None);

/// Files from this device in the walk, as commands.rs has it: the same dialog, the same reading.
/// The one that is chosen (`pick`) is made here first
#[cfg(not(target_os = "android"))]
pub fn add(app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
    use base64::Engine as _;
    let page = action["page"].as_str().unwrap_or_default();
    let dir = std::env::temp_dir().join("walk-picks");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (name, bytes) = match action["only"].as_str() {
        Some("image") => ("beach.png", base64::engine::general_purpose::STANDARD.decode(DOT).map_err(|e| e.to_string())?),
        Some("pdf") => ("tiles.pdf", b"%PDF-1.4".to_vec()),
        _ => ("plan.txt", b"abc".to_vec()),
    };
    let file = dir.join(name);
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    let picked = {
        crate::walk_dialog::answer(Some(file), "PagesFileDialog");
        crate::commands::page_files_ask(app, action["only"].as_str().unwrap_or_default())
    };
    // (nobody presses anything in another system's dialog here)
    #[cfg(not(target_os = "linux"))]
    let picked = { let _ = app; vec![commonty_shared_take::picked::Picked::at(file)] };
    Ok(crate::commands::page_files_read(picked, |name, f| {
        let (name, mut had) = (file_path(page, name)?, vec![]);
        std::io::Read::read_to_end(f, &mut had).map_err(|e| e.to_string())?;
        let size = had.len();
        FILES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(name.clone(), had);
        Ok(json!({ "name": name, "size": size }))
    }))
}
// one point of colour
const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/// The window's `pages` command in the walk. `spaces`: what the walk's `org` says of the spaces
pub fn pages(action: &Value, spaces: impl FnOnce() -> Value) -> Result<Value, String> {
    let mut guard = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    let p = guard.get_or_insert_with(|| seed(&spaces()));
    match action["do"].as_str().unwrap_or_default() {
        // what the window sent so far, for the steps to read
        "walk_sent" => return Ok(Value::Array(SENT.lock().unwrap_or_else(|e| e.into_inner()).clone())),
        // the same person's other device wrote in the page last opened: `edits`
        "walk_other" => {
            let page = p.handle(&json!({ "do": "open" }))?["last"].clone();
            return p.edited_elsewhere(page.as_str().ok_or("no page")?, [9; 32], &action["edits"]).map(|_| json!({}));
        }
        "walk_comment" => {
            let page = p.handle(&json!({ "do": "open" }))?["last"].clone();
            return p.commented_elsewhere(page.as_str().ok_or("no page")?, [9; 32], action["text"].as_str().unwrap_or_default()).map(|_| json!({}));
        }
        "walk_at_once" => {
            let of = |k: &str| action[k].as_str().unwrap_or_default();
            return p.written_at_once(of("page"), of("row"), of("prop"), &action["here"], [9; 32], &action["there"]).map(|_| json!({}));
        }
        // the row put back next has lost its values, as one an older app deleted may have
        // (pages_rows.rs has the tests with 0.14's own files)
        "walk_lost" => { LOST.store(true, Ordering::SeqCst); return Ok(json!({})); }
        "edit" | "db_edit" => {
            let kinds: Vec<&str> = action["edits"].as_array().into_iter().flatten().filter_map(|e| e["do"].as_str()).collect();
            SENT.lock().unwrap_or_else(|e| e.into_inner()).push(json!({ "page": action["page"], "edits": kinds.len(), "kinds": kinds }));
        }
        // the browser and the system's dialog are not here: what would open, and what would be saved
        "open_link" => { return Ok(json!({ "ok": commonty_app_pages::web_address(action["url"].as_str().unwrap_or_default()) })); }
        "live" => return crate::live::asked(action["url"].as_str().unwrap_or_default()).map(|url| json!({ "src": crate::frametest::live(url) })),
        // the system's dialog is a real one on Linux, answered as the step before it said
        // (`walk_export`: `to` a folder, "gone" one that goes meanwhile, "cancel"; `wait`: ms the work takes)
        "walk_export" => { *EXPORT.lock().unwrap_or_else(|e| e.into_inner()) = action.clone(); return Ok(json!({})); }
        "export_open" | "export_show" => {
            let file = places(|e| e.saved())?;
            *OPENED.lock().unwrap_or_else(|e| e.into_inner()) = json!({ "how": action["do"], "name": file.file_name().map(|n| n.to_string_lossy()) });
            return Ok(json!({ "ok": true }));
        }
        "walk_opened" => return Ok(OPENED.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        "walk_saved" => {
            let bytes = std::fs::read(places(|e| e.saved())?).map_err(|e| e.to_string())?;
            return Ok(json!({ "size": bytes.len(), "text": String::from_utf8_lossy(&bytes) }));
        }
        // a page's files, as attach.rs answers
        "file_put" => {
            let name = file_path(action["page"].as_str().unwrap_or_default(), action["name"].as_str().unwrap_or_default())?;
            return Ok(json!({ "name": name, "size": action["base64"].as_str().unwrap_or_default().len() / 4 * 3 }));
        }
        // (what was chosen in the dialog as it is; one point of colour, whatever the picture pasted)
        "file_show" => {
            use base64::Engine as _;
            let name = action["name"].as_str().unwrap_or_default();
            let had = FILES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|f| f.get(name)).map(|b| base64::engine::general_purpose::STANDARD.encode(b));
            return Ok(match had {
                Some(b) => json!({ "mime": commonty_app_core::message::mime_for(name), "base64": b }),
                None => json!({ "mime": "image/png", "base64": DOT }),
            });
        }
        // the page's copy of a photo or a file of the person's (page_own.rs)
        "take_own" => {
            let of = if action["photo"].is_string() { "photo.jpg" } else { action["file"].as_str().and_then(|f| f.rsplit('/').next()).ok_or("no file")? };
            return Ok(json!({ "name": file_path(action["page"].as_str().unwrap_or_default(), of)?, "size": 68 }));
        }
        // no website is asked in the walk
        "web_preview" => {
            let url = action["url"].as_str().unwrap_or_default();
            if !url.contains("example.com") { return Err("nowhere.example gave no preview".into()); }
            return Ok(json!({ "title": "Tiles & grout", "about": "How to lay tiles that stay where they are", "name": file_path(action["page"].as_str().unwrap_or_default(), "preview.jpg")? }));
        }
        "web_picture" => {
            if !action["url"].as_str().unwrap_or_default().contains("example.com") { return Err("There is no JPEG or PNG picture at that address".into()); }
            return Ok(json!({ "files": [{ "name": file_path(action["page"].as_str().unwrap_or_default(), "house.jpg")?, "size": 68 }] }));
        }
        "emoji_use" => {
            let id = action["id"].as_str().unwrap_or_default();
            let (name, _) = crate::walk_emoji::picture(id).ok_or("no such emoji")?;
            return Ok(json!({ "name": name, "file": file_path(action["page"].as_str().unwrap_or_default(), &format!("{id}.png"))? }));
        }
        // a page inside this one is not read yet, until it is said again
        "walk_unread" => { *UNREAD.lock().unwrap_or_else(|e| e.into_inner()) = action["waits"].clone(); return Ok(Value::Null); }
        "share" | "share_ready" if !UNREAD.lock().unwrap_or_else(|e| e.into_inner()).is_null() => return Ok(json!({ "waits": *UNREAD.lock().unwrap_or_else(|e| e.into_inner()) })),
        "share_ready" => return Ok(json!({ "waits": null })),
        // every other device is ravi's
        "writers" => {
            let of = |k: &str| action[k].as_array().into_iter().flatten().map(|x| (x.as_str().map_or_else(|| x.to_string(), String::from), json!({ "name": "ravi", "me": false }))).collect::<serde_json::Map<_, _>>();
            return Ok(json!({ "devices": of("devices"), "peers": of("peers") }));
        }
        "people" | "share" | "unshare" => {
            let page = id(&json!({ "id": action["page"] }));
            let mut with = WITH.lock().unwrap_or_else(|e| e.into_inner());
            let name = action["name"].as_str().map(String::from).or(action["person"].as_str().and_then(named)).unwrap_or_default();
            let mut l = with.take().filter(|w| w.0 == page).map(|w| w.1).unwrap_or_default();
            if action["do"] != "people" {
                if action["do"] == "share" && !["lingyun", "ravi"].contains(&name.as_str()) { *with = Some((page, l)); return Err(format!("Nobody here is called {name}")); }
                match l.iter().position(|(n, _)| *n == name) {
                    Some(i) if action["do"] == "unshare" => { l.remove(i); }
                    Some(i) => l[i].1 = action["rung"].as_str().unwrap_or("write").into(),
                    None => l.push((name, action["rung"].as_str().unwrap_or("write").into())),
                }
            }
            let mut all = vec![json!({ "key": "david", "name": "david", "me": true, "rung": "owner" })];
            all.extend(l.iter().map(|(n, r)| json!({ "key": key_of(n), "name": n, "me": false, "rung": r })));
            *with = Some((page, l));
            return Ok(json!({ "people": all, "manage": true }));
        }
        // the account is full, until it is said again
        "walk_full" => { FULL.store(action["on"] == true, Ordering::SeqCst); return Ok(Value::Null); }
        "files" => {
            let of = p.files_of(action["page"].as_str().unwrap_or_default())?;
            // (a page somebody else has: a photo of one's own did not go along)
            let has = p.handle(&json!({ "do": "read", "page": action["page"] }))?["blocks"].as_array().is_some_and(|l| l.iter().any(|b| b["photo"] == "ab12"));
            let loose = if has && WITH.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|w| action["page"] == *w.0 && !w.1.is_empty()) { json!([{ "photo": "ab12" }]) } else { json!([]) };
            return Ok(json!({ "files": of.into_iter().map(|n| if FULL.load(Ordering::SeqCst) { json!({ "name": n, "state": "here", "why": "account" }) } else { json!({ "name": n, "state": "here" }) }).collect::<Vec<_>>(), "loose": loose }));
        }
        _ => {}
    }
    let mut out = p.handle(action)?;
    // a folder of this name goes into a space that has room for two more
    if action["do"] == "import_plan" && action["paths"][0].as_str().is_some_and(|p| p.starts_with("Full/")) { out["fits"] = json!(2); }
    if action["edits"][0]["do"] == "put_back_row" && LOST.swap(false, Ordering::SeqCst) { out["lost"] = json!([action["edits"][0]["row"]]); }
    if let Some((page, l)) = WITH.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|w| action["do"] == "open" && !w.1.is_empty()) {
        for n in out["tree"].as_array_mut().into_iter().flatten().filter(|n| n["id"] == **page) { n["section"] = json!("shared"); n["with"] = json!(l.len()); }
    }
    if action["do"] == "open" && READS.load(Ordering::SeqCst) {
        for n in out["tree"].as_array_mut().into_iter().flatten().filter(|n| n["section"] != "private") { n["reads"] = json!(true); }
    }
    if action["do"] == "open" && HERE.load(Ordering::SeqCst) {
        for n in out["tree"].as_array_mut().into_iter().flatten().filter(|n| n["section"] != "private") { n["here"] = json!({ "since": 0, "full": false }); }
    }
    if action["do"] == "open" && PROBLEMS.load(Ordering::SeqCst) {
        out["problems"] = json!(["…/0000000000000099 (an update) not a Pages object (its header is missing or wrong)"]);
    }
    Ok(out)
}

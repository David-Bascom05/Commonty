//! The walk's Pages (docs/design/pages.md): the pages command's own rules
//! (app-core's `Pages`, in memory) over a made-up world: a few pages, a
//! database, a page in a shared space. Storage is not here: the walk is the
//! window's own screens. A few walk-only actions say what the window sent
//! (`walk_sent`), write as another device (`walk_other`) and make the sidebar's "could not be taken" notice appear
use commonty_app_pages::pages::{file_path, Pages};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static PROBLEMS: AtomicBool = AtomicBool::new(false);
static WORLD: Mutex<Option<Pages>> = Mutex::new(None);
// what the window sent to edit: (page, how many edits, their kinds), in order
static SENT: Mutex<Vec<Value>> = Mutex::new(Vec::new());

// the export saved last
static SAVED: Mutex<Value> = Mutex::new(Value::Null);

/// The walk-world setting Pages reads: `pagesProblems` (Pages is on Home
/// as every app is: `pages` in the world is no switch)
pub fn set(world: &Value) {
    if let Some(on) = world["pagesProblems"].as_bool() {
        PROBLEMS.store(on, Ordering::SeqCst);
    }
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
        "edit" | "db_edit" => {
            let kinds: Vec<&str> = action["edits"].as_array().into_iter().flatten().filter_map(|e| e["do"].as_str()).collect();
            SENT.lock().unwrap_or_else(|e| e.into_inner()).push(json!({ "page": action["page"], "edits": kinds.len(), "kinds": kinds }));
        }
        // the browser and the system's dialog are not here: what would open, and what would be saved
        "open_link" => { return Ok(json!({ "ok": commonty_app_pages::web_address(action["url"].as_str().unwrap_or_default()) })); }
        "export" => {
            let (name, bytes) = commonty_app_pages::exported(&p.handle(action)?)?;
            *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = json!({ "name": name, "size": bytes.len(), "text": String::from_utf8_lossy(&bytes) });
            return Ok(json!({ "ok": true }));
        }
        "walk_saved" => return Ok(SAVED.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        // a page's files, as attach.rs answers
        "file_put" => {
            let name = file_path(action["page"].as_str().unwrap_or_default(), action["name"].as_str().unwrap_or_default())?;
            return Ok(json!({ "name": name, "size": action["base64"].as_str().unwrap_or_default().len() / 4 * 3 }));
        }
        // (one point of colour, whatever the picture)
        "file_show" => return Ok(json!({ "mime": "image/png", "base64": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==" })),
        "emoji_use" => {
            let id = action["id"].as_str().unwrap_or_default();
            let (name, _) = crate::walk_emoji::picture(id).ok_or("no such emoji")?;
            return Ok(json!({ "name": name, "file": file_path(action["page"].as_str().unwrap_or_default(), &format!("{id}.png"))? }));
        }
        "files" => {
            let of = p.files_of(action["page"].as_str().unwrap_or_default())?;
            return Ok(json!({ "files": of.into_iter().map(|n| json!({ "name": n, "state": "here" })).collect::<Vec<_>>() }));
        }
        _ => {}
    }
    let mut out = p.handle(action)?;
    if action["do"] == "open" && PROBLEMS.load(Ordering::SeqCst) {
        out["problems"] = json!(["…/0000000000000099 (an update) not a Pages object (its header is missing or wrong)"]);
    }
    Ok(out)
}

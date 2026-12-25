//! The walk's Pages (docs/design/pages.md): the pages command's own rules
//! (app-core's `Pages`, in memory) over a made-up world: a few pages, a
//! database, a page in a shared space. Storage is not here: the walk is the
//! window's own screens. A few walk-only actions say what the window sent
//! (`walk_sent`), make the sidebar's "could not be taken" notice appear and
//! make the command fail (`pagesFail`, as locked or a full disk would)
use commonty_app_core::pages::Pages;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static ON: AtomicBool = AtomicBool::new(false);
static PROBLEMS: AtomicBool = AtomicBool::new(false);
// how many times another person has "typed" (walk_remote): what the window's cheap question is answered with
static REMOTE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
// the pages command failing, as it does locked or with a full disk
static FAIL: AtomicBool = AtomicBool::new(false);
// the pages command refusing an edit, as it does a block that is not there
static REFUSE: AtomicBool = AtomicBool::new(false);
static WORLD: Mutex<Option<Pages>> = Mutex::new(None);
// what the window sent to edit: (page, how many edits, their kinds), in order
static SENT: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// Whether Pages is on in the walk's world (the apps the status lists)
pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

/// The walk-world settings Pages reads: `pages` (the app on or off), `pagesProblems`
pub fn set(world: &Value) {
    if let Some(on) = world["pages"].as_bool() {
        ON.store(on, Ordering::SeqCst);
    }
    if let Some(on) = world["pagesProblems"].as_bool() {
        PROBLEMS.store(on, Ordering::SeqCst);
    }
    if let Some(on) = world["pagesFail"].as_bool() {
        FAIL.store(on, Ordering::SeqCst);
    }
    if let Some(on) = world["pagesRefuse"].as_bool() {
        REFUSE.store(on, Ordering::SeqCst);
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
        // real text: a name and notes as long as a person writes them, and a word with no spaces in it, dated
        // within the month so every view and every size has something long to hold
        { "do": "add_column", "column": "notes", "def": { "name": "Notes", "type": "text" } },
        { "do": "add_row", "row": "r3" },
        { "do": "set_cell", "row": "r3", "prop": "name", "value": "The long job of taking the old kitchen floor up and laying the new tiles before the family comes to stay for the whole week" },
        { "do": "set_cell", "row": "r3", "prop": "notes", "value": "Ask the neighbour about the borrowed cutter, and check the Verylongwordwithoutanyspacesatalltotestwrappingofanunbrokenstringinacell first" },
        { "do": "set_cell", "row": "r3", "prop": "cost", "value": 1250 }, { "do": "set_cell", "row": "r3", "prop": "st", "value": "todo" },
        { "do": "set_cell", "row": "r3", "prop": "due", "value": { "date": today + 86_400_000 } },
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
        // another person's typing on the open page, as the sync would bring it in: not something the window sent
        "remote" => return Ok(json!({ "n": REMOTE.load(Ordering::SeqCst) })),
        "walk_remote" => {
            REMOTE.fetch_add(1, Ordering::SeqCst);
            // another device's new page, as its objects would bring it in
            if let Some(title) = action["add_page"].as_str() {
                let id = p.handle(&json!({ "do": "add_page", "section": "private" }))?["id"].as_str().ok_or("no page")?.to_string();
                return p.handle(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_title", "title": title }] }));
            }
            let page = p.handle(&json!({ "do": "open" }))?["last"].as_str().ok_or("no page is open")?.to_string();
            return p.handle(&json!({ "do": "edit", "page": page, "edits": action["edits"] }));
        }
        // what the window sent so far, for the steps to read
        "walk_sent" => return Ok(Value::Array(SENT.lock().unwrap_or_else(|e| e.into_inner()).clone())),
        "edit" | "db_edit" if FAIL.load(Ordering::SeqCst) => return Err("locked".into()),
        "edit" | "db_edit" if REFUSE.load(Ordering::SeqCst) => return Err("no such block".into()),
        _ => {}
    }
    let mut out = p.handle(action)?;
    if action["do"] == "read" {
        out["remote"] = json!(REMOTE.load(Ordering::SeqCst));
    }
    // what was kept, in the order it came (a refused or failed call is not here)
    if matches!(action["do"].as_str(), Some("edit" | "db_edit")) {
        let kinds: Vec<&str> = action["edits"].as_array().into_iter().flatten().filter_map(|e| e["do"].as_str()).collect();
        let texts: Vec<&str> = action["edits"].as_array().into_iter().flatten().filter(|e| e["do"] == "set_text").filter_map(|e| e["text"].as_str()).collect();
        SENT.lock().unwrap_or_else(|e| e.into_inner()).push(json!({ "page": action["page"], "edits": kinds.len(), "kinds": kinds, "texts": texts }));
    }
    if action["do"] == "open" && PROBLEMS.load(Ordering::SeqCst) {
        out["problems"] = json!(["…/0000000000000099 (an update) not a Pages object (its header is missing or wrong)"]);
    }
    Ok(out)
}

//! Each Pages action while a sync is held (app/actions.tsv)
use crate::prelude::*;
use commonty_app_device::testing::*;
use serde_json::{json, Value};

fn step<'s>(does: &mut Actions<'s, '_>, laptop: &'s commonty_app_device::device::Device, a: Value) {
    let name = a["do"].as_str().unwrap().to_string();
    does.act("pages", &name, move || laptop.pages(&a).map(drop));
}

#[test]
fn what_each_pages_action_does_while_a_sync_is_held() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let laptop = alone(tmp.path());
    laptop.unlock(Some(PIN)).unwrap();
    let laptop = &laptop;
    let ask = |a: Value| laptop.pages(&a).unwrap_or_else(|e| panic!("{a}: {e}"));
    ask(json!({ "do": "open" }));
    let new = || ask(json!({ "do": "add_page", "section": "private" }))["id"].as_str().unwrap().to_string();
    let (page, under, gone, other) = (new(), new(), new(), new());
    let block = ask(json!({ "do": "read", "page": page }))["blocks"][0]["id"].as_str().unwrap().to_string();
    ask(json!({ "do": "delete_page", "page": gone }));
    ask(json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": block, "new": "d", "type": "text" }, { "do": "set_text", "block": "d", "text": "see the kitchen" }] }));
    let second = ask(json!({ "do": "read", "page": page }))["blocks"][1]["id"].as_str().unwrap().to_string();
    during_a_held_sync(laptop, &["pages"], |does| {
        for a in [
            json!({ "do": "open" }),
            json!({ "do": "read", "page": page }),
            json!({ "do": "behind" }),
            json!({ "do": "search", "query": "reno" }),
            json!({ "do": "prefs_read" }),
            json!({ "do": "deleted" }),
            json!({ "do": "comment_list", "page": page }),
            json!({ "do": "history", "page": page }),
            json!({ "do": "export", "page": page, "format": "markdown" }),
            json!({ "do": "add_page", "section": "private" }),
            json!({ "do": "edit", "page": page, "edits": [{ "do": "set_text", "block": block, "text": "Reno plan" }] }),
            json!({ "do": "comment_add", "page": page, "block": block, "text": "why" }),
            json!({ "do": "duplicate", "page": page }),
            json!({ "do": "move_page", "page": under, "parent": page }),
            json!({ "do": "delete_page", "page": under }),
            json!({ "do": "put_back", "page": gone }),
            json!({ "do": "prefs", "resume": false }),
        ] {
            step(does, laptop, a);
        }
        step(does, laptop, json!({ "do": "links_to", "page": other }));
        // two changes within a page, each with a row of its own
        for (name, change) in [
            ("link", json!({ "do": "link", "block": second, "start": 0, "end": 3, "page": other })),
            ("move_block", json!({ "do": "move_block", "block": second, "after": null })),
        ] {
            let a = json!({ "do": "edit", "page": page, "edits": [change] });
            does.act("pages", name, move || laptop.pages(&a).map(drop));
        }
    });
}

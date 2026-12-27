//! A page as a stranger gets it through a link, with the door's own program
//! and two boxes (commonty_app_device::testing::links).
use crate::attach::PageFilesExt;
use crate::PagesExt;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::links::*;
use serde_json::{json, Value};

fn page(d: &Device, parent: Option<&str>, title: &str, text: &str) -> (String, String) {
    let id = d.pages(&json!({ "do": "add_page", "parent": parent, "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
    let line = d.pages(&json!({ "do": "read", "page": id })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
    d.pages(&json!({ "do": "edit", "page": id, "edits": [{ "do": "set_title", "title": title }, { "do": "set_text", "block": line, "text": text }] })).unwrap();
    (id, line)
}

#[test]
fn a_page_opens_for_a_stranger_with_its_files_and_without_the_pages_not_chosen() {
    crate::register();
    let w = world();
    let d = &w.ann;
    let (trip, line) = page(d, None, "Trip", "Pack the tent");
    page(d, Some(&trip), "Money", "none left");
    let map: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let f = d.page_file_add(&trip, "map.png", &mut map.as_slice()).unwrap();
    d.pages(&json!({ "do": "edit", "page": trip, "edits": [{ "do": "add_block", "after": line, "new": "n", "type": "file" }, { "do": "set_prop", "block": "n", "key": "name", "value": f["name"] }] })).unwrap();
    sync(d);

    let make = |from: String| ask(d, json!({ "do": "make", "app": "pages", "from": [from] }))["made"].as_str().unwrap().to_string();
    let one = make(format!("page/{trip}"));
    let address = |id: &str| ready(d, id)["address"].as_str().unwrap().to_string();
    let at = address(&one);
    until("the page and its file", || { d.links_now(); (opened(w.site, &at, None).ok()?.1.len() == 3).then_some(()) });
    let (list, got) = opened(w.site, &at, None).unwrap();
    assert_eq!((list.kind.as_str(), list.title.as_str()), ("pages", "Trip"));
    assert_eq!(got["files/map.png"], map);
    let lines: Value = serde_json::from_slice(&got["Trip.md#lines"]).unwrap();
    assert_eq!((lines[0]["text"].as_str(), lines[1]["type"].as_str(), lines[1]["name"].as_str(), lines.as_array().unwrap().len()), (Some("Pack the tent"), Some("file"), Some("map.png"), 2));
    let text = String::from_utf8(got["Trip.md"].clone()).unwrap();
    assert!(text.starts_with("# Trip\n") && text.contains("Pack the tent"));
    // nothing of the page inside, and no name anything is kept by
    for not in ["Money", "none left", trip.as_str()] { assert!(!lines.to_string().contains(not) && !text.contains(not), "{not}"); }

    // with the pages inside, when that is what was chosen
    let both = address(&make(format!("pages/{trip}")));
    assert!(String::from_utf8(opened(w.site, &both, None).unwrap().1["Trip.md"].clone()).unwrap().contains("none left"));

    // it follows the page, and ends with it
    d.pages(&json!({ "do": "edit", "page": trip, "edits": [{ "do": "set_text", "block": line, "text": "Leave the tent" }] })).unwrap();
    until("the link follows the page", || { d.links_now(); String::from_utf8_lossy(&opened(w.site, &at, None).ok()?.1["Trip.md"]).contains("Leave the tent").then_some(()) });
    d.pages(&json!({ "do": "delete_page", "page": trip })).unwrap();
    assert_eq!(link(d, &one).unwrap()["state"], "gone");
    until("a deleted page is shown to nobody", || { d.links_now(); opened(w.site, &at, None).map_or(Some(()), |(l, _)| l.items.is_empty().then_some(())) });
    d.lock(Why::Asked);
    w.rt.shutdown_background();
}

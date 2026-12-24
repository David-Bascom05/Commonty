//! A page open on one device while the same paragraph is continued on another,
//! over two real storage clients. The window here knows only what it has read
//! and typed since, as the screen does
use crate::tests::{open_with, sync_open, two_devices};
use crate::{Disk, Open};
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct Side { open: Option<Open>, client: Client, app: PathBuf, page: String, window: Vec<(String, String)>, drawn: Option<u64> }

impl Side {
    fn new(app: PathBuf, mut client: Client) -> Side {
        let open = Some(open_with(app.join("pages"), &mut client));
        Side { open, client, app, page: String::new(), window: vec![], drawn: None }
    }
    fn ask(&mut self, a: Value) -> Value { self.open.as_mut().unwrap().pages.handle(&a).unwrap_or_else(|e| panic!("{a}: {e}")) }
    fn read(&mut self, a: Value) -> (Vec<(String, String)>, Option<u64>) {
        let r = self.ask(a);
        (r["blocks"].as_array().unwrap().iter().map(|b| (b["id"].as_str().unwrap().into(), b["text"].as_str().unwrap().into())).collect(), r["drawn"].as_u64())
    }
    fn text(&mut self) -> String {
        let page = self.page.clone();
        self.read(json!({ "do": "read", "page": page })).0.into_iter().map(|b| b.1).collect::<Vec<_>>().join("|")
    }
    fn draw(&mut self) {
        let (page, on) = (self.page.clone(), self.drawn);
        (self.window, self.drawn) = self.read(json!({ "do": "read", "page": page, "window": true, "on": on }));
    }
    fn edit(&mut self, e: Value) {
        let (page, on) = (self.page.clone(), self.drawn);
        self.ask(json!({ "do": "edit", "page": page, "on": on, "edits": [e] }));
        let o = self.open.as_mut().unwrap();
        o.pages.after_edit(&mut Disk { dir: &o.dir, seal: o.seal, device: o.device }, 1_000).unwrap();
    }
    // the block's text is now `text` in this window
    fn becomes(&mut self, i: usize, text: String) {
        let id = self.window[i].0.clone();
        self.window[i].1 = text.clone();
        self.edit(json!({ "do": "set_text", "block": id, "text": text }));
    }
    fn types(&mut self, i: usize, at: usize, what: &str) {
        let mut t: Vec<char> = self.window[i].1.chars().collect();
        t.splice(at..at, what.chars());
        self.becomes(i, t.into_iter().collect());
    }
    // whether the window is told to read its page again
    fn sync(&mut self) -> bool {
        self.client.sync().unwrap();
        let came = sync_open(&mut self.open, &self.app, &mut self.client);
        self.client.sync().unwrap();
        came
    }
}

// a page with `text` in its one block, drawn on both
fn pair(dir: &Path, text: &str) -> (Side, Side) {
    let (a, b) = two_devices(dir);
    let (mut a, mut b) = (Side::new(dir.join("a"), a), Side::new(dir.join("b"), b));
    a.page = a.ask(json!({ "do": "add_page", "section": "private" }))["id"].as_str().unwrap().into();
    b.page = a.page.clone();
    a.draw();
    a.becomes(0, text.into());
    a.sync();
    b.sync();
    b.draw();
    assert_eq!(b.text(), text);
    (a, b)
}

// typed right after the window took the text in, or in the moment before
#[test]
fn a_paragraph_continued_elsewhere_is_there_after_the_next_key_here() {
    for told in [true, false] {
        let tmp = tempfile::TempDir::new().unwrap();
        let (mut a, mut b) = pair(tmp.path(), "start");
        b.types(0, 5, " on the phone");
        b.sync();
        assert!(a.sync(), "the window is told");
        if told { a.draw(); }
        a.types(0, 5, "!");
        for s in [&mut a, &mut b] { s.sync(); }
        for s in [&mut a, &mut b] { s.sync(); }
        // typed before the window showed it: both at the very same place, one after the other
        let got = a.text();
        assert!(got == "start! on the phone" || !told && got == "start on the phone!", "told {told}: {got:?}");
        assert_eq!(b.text(), got);
        assert!(!a.sync(), "told again, and nothing came");
    }
}

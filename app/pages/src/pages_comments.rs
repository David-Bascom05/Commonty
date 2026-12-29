// Comments on a page (docs/design/pages.md, Comments, mentions and
// assigning): threads kept in a document of their own beside the page, so a
// person who may only comment can write there and nowhere else. A thread is
// anchored to a block (or the page), holds its replies, and is resolved or
// reopened. One about chosen words also has `on`: the lasting names of their first and
// last letter, and the words. Names are not kept here: a comment carries the writing device's
// key and the window shows who that is
use super::*;

pub const MAX_COMMENT: usize = 10_000;
const MAX_REPLIES: usize = 500;
const MAX_THREADS: usize = 5_000;
// of the words a comment is about, what is kept to show and to look for
const MAX_WORDS: usize = 300;

/// A page's comments document: named from the page, the same on every device
pub fn comments_id(page: &DocId) -> DocId {
    let h = Sha256::digest([b"commonty pages comments v1/".as_slice(), page].concat());
    h[..16].try_into().unwrap()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64)
}

impl Pages {
    /// The devices of the person's own account: what they wrote is "mine", also among other people's
    pub fn owned_by(&mut self, devices: Vec<DeviceKey>) { self.own.extend(devices); }

    /// The page a comments document belongs to, from this device's own sidebar
    pub(super) fn comments_of(&self, doc: &DocId) -> Option<String> {
        self.every_page().into_iter().map(|(p, _)| p).find(|p| unhex(p).is_some_and(|id| comments_id(&id) == *doc))
    }

    fn comments_doc(&mut self, page: &str) -> Result<&mut Doc, String> {
        let pid = unhex(page).ok_or("not a page")?;
        if self.find(page).is_none() { return Err("no such page".into()); }
        let cid = comments_id(&pid);
        if !self.pages.contains_key(&cid) {
            self.pages.insert(cid, Doc::new(cid, &self.device).map_err(err)?);
        }
        Ok(self.pages.get_mut(&cid).unwrap())
    }

    pub(super) fn comment(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let pid = unhex(&page).ok_or("not a page")?;
        let device = hex_short(&self.device);
        // (a line made in this window is stored by its lasting name)
        let block = a["block"].as_str().map(|b| self.real(pid, b));
        if block.as_ref().is_some_and(|b| b.len() > 64) { return Err("not a line".into()); }
        let on = match (&block, a["from"].as_u64(), a["to"].as_u64()) {
            (Some(b), Some(from), Some(to)) => {
                let d = self.page_doc(&page)?;
                let (first, last) = d.hold(b, from as usize, to as usize).ok_or("no words there")?;
                let words: String = d.held(b, &first, &last).map(|at| cut(&words_of(d, b), at)).unwrap_or_default().chars().take(MAX_WORDS).collect();
                Some(json!({ "first": first, "last": last, "words": words }))
            }
            _ => None,
        };
        let d = self.comments_doc(&page)?;
        let mut threads = d.entries("threads");
        let text = |a: &Value| -> Result<String, String> {
            let t = a["text"].as_str().ok_or("no text")?.trim().to_string();
            if t.is_empty() || t.len() > MAX_COMMENT { return Err("a comment is 1 to 10,000 characters".into()); }
            Ok(t)
        };
        let out = match a["do"].as_str() {
            Some("comment_add") => {
                if threads.len() >= MAX_THREADS { return Err("too many threads".into()); }
                let mut id = [0u8; 8];
                getrandom::getrandom(&mut id).map_err(err)?;
                let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
                let mut t = json!({ "id": id, "block": block, "resolved": false,
                    "replies": [{ "device": device, "at": now_ms(), "text": text(a)? }] });
                if let Some(on) = on { t["on"] = on; }
                d.put_entry("threads", &id, &t).map_err(err)?;
                json!({ "id": id })
            }
            Some("comment_reply") => {
                let id = a["thread"].as_str().ok_or("no thread")?;
                let mut t = threads.remove(id).ok_or("no such thread")?;
                let replies = t["replies"].as_array_mut().ok_or("a thread has replies")?;
                if replies.len() >= MAX_REPLIES { return Err("that thread is full".into()); }
                replies.push(json!({ "device": device, "at": now_ms(), "text": text(a)? }));
                d.put_entry("threads", id, &t).map_err(err)?;
                json!({ "ok": true })
            }
            Some("comment_resolve") => {
                let id = a["thread"].as_str().ok_or("no thread")?;
                let mut t = threads.remove(id).ok_or("no such thread")?;
                t["resolved"] = json!(a["resolved"].as_bool().unwrap_or(true));
                d.put_entry("threads", id, &t).map_err(err)?;
                json!({ "ok": true })
            }
            _ => return Err("unknown comment action".into()),
        };
        self.touched.push(comments_id(&pid));
        Ok(out)
    }

    pub(super) fn comment_list(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        // the person's, from whichever device of theirs, also one that is gone
        let mine: HashSet<String> = self.own.iter().chain([&self.device]).map(hex_short).collect();
        // by the name the window knows the line by
        let pid = unhex(&page);
        let back: HashMap<String, String> = self.alias.iter().filter(|((p, _), _)| pid == Some(*p)).map(|((_, k), v)| (v.clone(), k.clone())).collect();
        let d = self.comments_doc(&page)?;
        let mut threads: Vec<Value> = d.entries("threads").into_values().collect();
        // oldest thread first
        threads.sort_by_key(|t| t["replies"][0]["at"].as_u64().unwrap_or(0));
        // the words one is about, and where they are now: other people's apps wrote them too
        if threads.iter().any(|t| t["on"].is_object()) {
            let d = self.page_doc(&page)?;
            let texts: Vec<(String, String)> = d.blocks().into_iter().map(|b| (b.id, b.text.into_iter().map(|s| s.text).collect())).collect();
            for t in threads.iter_mut() {
                let Some(on) = t.as_object_mut().and_then(|t| t.remove("on")) else { continue };
                let words = on["words"].as_str().filter(|w| !w.trim().is_empty() && w.chars().count() <= MAX_WORDS);
                let (Some(words), Some(b)) = (words, t["block"].as_str().map(str::to_string)) else { continue };
                t["words"] = json!(words);
                let held = on["first"].as_str().zip(on["last"].as_str()).filter(|(f, l)| f.len() < 64 && l.len() < 64).and_then(|(f, l)| d.held(&b, f, l));
                if let Some((block, (from, to))) = held.map(|at| (b.clone(), at)).or_else(|| found(&texts, &b, words)) {
                    t["block"] = json!(block);
                    t["at"] = json!([from, to]);
                }
            }
        }
        for t in threads.iter_mut() {
            if let Some(k) = t["block"].as_str().and_then(|b| back.get(b)) { t["block"] = json!(k); }
            if let Some(rs) = t["replies"].as_array_mut() {
                for r in rs { let me = r["device"].as_str().is_some_and(|d| mine.contains(d)); r["mine"] = json!(me); }
            }
        }
        Ok(json!({ "threads": threads }))
    }
}

fn words_of(d: &Doc, block: &str) -> String {
    d.blocks().into_iter().find(|b| b.id == block).map(|b| b.text.into_iter().map(|s| s.text).collect()).unwrap_or_default()
}
// from one place to another, in UTF-16 units
fn cut(text: &str, (from, to): (usize, usize)) -> String {
    let mut units = 0;
    text.chars().filter(|c| { let at = units; units += c.len_utf16(); at >= from && at < to }).collect()
}
// words whose letters are gone (their line was parted, or they were cut and put elsewhere):
// where they stand once in their line, or once in the whole page
fn found(texts: &[(String, String)], block: &str, words: &str) -> Option<(String, (usize, usize))> {
    let units = |t: &str| t.encode_utf16().count();
    let once = |among: Vec<&(String, String)>| {
        let mut all = among.into_iter().flat_map(|(id, t)| t.match_indices(words).map(move |(i, w)| (id.clone(), (units(&t[..i]), units(&t[..i]) + units(w)))));
        all.next().filter(|_| all.next().is_none())
    };
    once(texts.iter().filter(|(id, _)| id == block).collect()).or_else(|| once(texts.iter().collect()))
}

fn hex_short(d: &DeviceKey) -> String {
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> (Pages, String) {
        let mut p = Pages::new([7; 32]);
        let page = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        (p, page)
    }

    #[test]
    fn threads_replies_and_resolving() {
        let (mut p, page) = page();
        let t = p.handle(&json!({ "do": "comment_add", "page": page, "block": "b1", "text": " first " })).unwrap()["id"].as_str().unwrap().to_string();
        p.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "second" })).unwrap();
        let l = p.handle(&json!({ "do": "comment_list", "page": page })).unwrap();
        let th = &l["threads"][0];
        assert_eq!((th["block"].as_str(), th["resolved"].as_bool()), (Some("b1"), Some(false)));
        assert_eq!(th["replies"].as_array().unwrap().len(), 2);
        assert_eq!(th["replies"][0]["text"], "first");
        assert_eq!(th["replies"][1]["mine"], true);
        p.handle(&json!({ "do": "comment_resolve", "page": page, "thread": t })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"][0]["resolved"], true);
        p.handle(&json!({ "do": "comment_resolve", "page": page, "thread": t, "resolved": false })).unwrap();
        assert_eq!(p.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"][0]["resolved"], false);
    }

    // a line just typed: stored by the name it keeps, told by the window's
    #[test]
    fn a_new_lines_comment_stays_with_it() {
        let (mut p, page) = page();
        p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": "new-1", "type": "text" }, { "do": "set_text", "block": "new-1", "text": "Paint" }] })).unwrap();
        p.handle(&json!({ "do": "comment_add", "page": page, "block": "new-1", "text": "which colour?" })).unwrap();
        let line = |p: &mut Pages| p.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"][0]["block"].as_str().unwrap().to_string();
        assert_eq!(line(&mut p), "new-1");
        p.alias.clear();
        let lasting = line(&mut p);
        assert_ne!(lasting, "new-1");
        let read = p.handle(&json!({ "do": "read", "page": page })).unwrap();
        assert!(read["blocks"].as_array().unwrap().iter().any(|b| b["id"] == lasting && b["text"] == "Paint"), "{read}");
        assert!(p.handle(&json!({ "do": "comment_add", "page": page, "block": "x".repeat(65), "text": "x" })).is_err());
    }

    // chosen words: the comment goes where they go, whatever is written around them, on another
    // device too; and once they are gone it is the line's
    #[test]
    fn a_comment_on_words_goes_with_them() {
        use crate::pages::tests::{edit, mem, public, World};
        let w = World::default();
        let links = vec![vec![public(1), public(2)]];
        let (mut ma, mb) = (mem(&w, 1, links.clone()), mem(&w, 2, links));
        let mut a = Pages::new(ma.device());
        let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        edit(&mut a, &page, json!([{ "do": "add_block", "after": null, "new": "n", "type": "text" }, { "do": "set_text", "block": "n", "text": "🎨 Paint the door blue" }]));
        let add = |p: &mut Pages, from: usize, to: usize| p.handle(&json!({ "do": "comment_add", "page": page, "block": "n", "from": from, "to": to, "text": "which one?" }));
        add(&mut a, 13, 17).unwrap();
        assert!(add(&mut a, 5, 5).is_err() && add(&mut a, 90, 99).is_err(), "no words");
        let one = |p: &mut Pages| p.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"][0].clone();
        let t = one(&mut a);
        assert_eq!((&t["words"], &t["at"], &t["on"]), (&json!("door"), &json!([13, 17]), &Value::Null));
        // written before them, and in them
        edit(&mut a, &page, json!([{ "do": "set_text", "block": "n", "text": "🎨 Now Paint the door blue" }, { "do": "set_text", "block": "n", "text": "🎨 Now Paint the do-or blue" }]));
        assert_eq!(one(&mut a)["at"], json!([17, 22]));
        a.push(&mut ma).unwrap();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        let t = one(&mut b);
        assert_eq!((&t["words"], &t["at"]), (&json!("door"), &json!([17, 22])));
        // gone, it is the line's; the words stay to be read
        edit(&mut a, &page, json!([{ "do": "set_text", "block": "n", "text": "🎨 Now Paint blue" }]));
        let t = one(&mut a);
        assert_eq!((&t["words"], &t["at"], &t["block"]), (&json!("door"), &Value::Null, &json!("n")));
        // and written elsewhere, once, it is there
        edit(&mut a, &page, json!([{ "do": "add_block", "after": "n", "new": "m", "type": "text" }, { "do": "set_text", "block": "m", "text": "a door" }]));
        let t = one(&mut a);
        assert_eq!((&t["at"], &t["block"]), (&json!([2, 6]), &json!("m")));
    }

    // what another person's app may have written there
    #[test]
    fn words_that_are_none_leave_the_comment_on_its_line() {
        let (mut p, page) = page();
        let block = p.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].clone();
        for (i, on) in [json!(1), json!({}), json!({ "words": 3 }), json!({ "words": "x".repeat(MAX_WORDS + 1), "first": "0@1", "last": "0@1" }),
            json!({ "words": "w", "first": "x".repeat(99), "last": "?" }), json!({ "words": "w", "first": "2147483647@18446744073709551615", "last": "-5@7" })].into_iter().enumerate() {
            let t = json!({ "id": format!("t{i}"), "block": block, "resolved": false, "on": on, "replies": [{ "device": "aa", "at": i, "text": "x" }] });
            p.comments_doc(&page).unwrap().put_entry("threads", &format!("t{i}"), &t).unwrap();
        }
        let l = p.handle(&json!({ "do": "comment_list", "page": page })).unwrap();
        for t in l["threads"].as_array().unwrap() { assert_eq!((&t["block"], &t["at"], &t["on"]), (&block, &Value::Null, &Value::Null), "{t}"); }
    }

    #[test]
    fn what_comments_refuse() {
        let (mut p, page) = page();
        for bad in [json!({ "do": "comment_add", "page": page, "text": "" }), json!({ "do": "comment_add", "page": page, "text": "   " }),
            json!({ "do": "comment_add", "page": page, "text": "x".repeat(MAX_COMMENT + 1) }),
            json!({ "do": "comment_add", "page": "0".repeat(32), "text": "x" }),
            json!({ "do": "comment_reply", "page": page, "thread": "nope", "text": "x" }),
            json!({ "do": "comment_resolve", "page": page, "thread": "nope" })] {
            assert!(p.handle(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn comments_travel_as_comments() {
        use crate::pages::tests::{mem, public, World};
        let w = World::default();
        let links = vec![vec![public(1), public(2)]];
        let (mut ma, mb) = (mem(&w, 1, links.clone()), mem(&w, 2, links));
        let mut a = Pages::new(ma.device());
        let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        a.handle(&json!({ "do": "comment_add", "page": page, "text": "hello" })).unwrap();
        a.push(&mut ma).unwrap();
        let mut b = Pages::new(mb.device());
        b.pull(&mb).unwrap();
        assert_eq!(b.refused(), 0, "the comments' updates pass the check as comments");
        let l = b.handle(&json!({ "do": "comment_list", "page": page })).unwrap();
        assert_eq!(l["threads"][0]["replies"][0]["text"], "hello");
        // the same person's, from another device of theirs
        assert_eq!(l["threads"][0]["replies"][0]["mine"], true);
    }

    // every device was lost, and the old one is taken out of the account on the new one: what was said from
    // the old ones is still the person's, also when Pages opens again. Somebody else's is not
    #[test]
    fn a_comment_is_its_persons_on_whichever_device() {
        use crate::pages::tests::{mem, public, World};
        let w = World::default();
        let mut old = mem(&w, 1, vec![vec![public(1)]]);
        let mut a = Pages::new(old.device());
        let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let t = a.handle(&json!({ "do": "comment_add", "page": page, "text": "from the lost one" })).unwrap()["id"].as_str().unwrap().to_string();
        a.push(&mut old).unwrap();
        let mut new = mem(&w, 2, vec![vec![public(1)], vec![public(1), public(2)]]);
        let mut b = Pages::new(new.device());
        b.pull(&new).unwrap();
        let theirs = json!({ "id": t, "block": null, "resolved": false, "replies": [
            { "device": hex_short(&public(1)), "at": 1, "text": "from the lost one" }, { "device": hex_short(&public(9)), "at": 2, "text": "somebody else's" }] });
        b.comments_doc(&page).unwrap().put_entry("threads", &t, &theirs).unwrap();
        b.save(&mut new, true).unwrap();
        new.links.push(vec![public(2)]);
        b.pull(&new).unwrap();
        let mut again = Pages::new(new.device());
        assert!(again.restore(&new).unwrap());
        again.pull(&new).unwrap();
        for p in [&mut b, &mut again] {
            let l = p.handle(&json!({ "do": "comment_list", "page": page })).unwrap();
            let mine: Vec<bool> = l["threads"][0]["replies"].as_array().unwrap().iter().map(|r| r["mine"].as_bool().unwrap()).collect();
            assert_eq!(mine, [true, false]);
        }
    }
}

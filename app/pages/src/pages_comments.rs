// Comments on a page (docs/design/pages.md, Comments, mentions and
// assigning): threads kept in a document of their own beside the page, so a
// person who may only comment can write there and nowhere else. A thread is
// anchored to a block (or the page), holds its replies, and is resolved or
// reopened. Names are not kept here: a comment carries the writing device's
// key and the window shows who that is
use super::*;

pub const MAX_COMMENT: usize = 10_000;
const MAX_REPLIES: usize = 500;
const MAX_THREADS: usize = 5_000;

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
                let t = json!({ "id": id, "block": block, "resolved": false,
                    "replies": [{ "device": device, "at": now_ms(), "text": text(a)? }] });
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
        for t in threads.iter_mut() {
            if let Some(k) = t["block"].as_str().and_then(|b| back.get(b)) { t["block"] = json!(k); }
            if let Some(rs) = t["replies"].as_array_mut() {
                for r in rs { let me = r["device"].as_str().is_some_and(|d| mine.contains(d)); r["mine"] = json!(me); }
            }
        }
        Ok(json!({ "threads": threads }))
    }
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

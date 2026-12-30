// Comments on a page (docs/design/pages.md, Comments, mentions and
// assigning): threads kept in a document of their own beside the page, so a
// person who may only comment can write there and nowhere else. A thread is
// anchored to a block (or the page), holds its replies, and is resolved or
// reopened. One about chosen words also has `on`: the lasting names of their first and
// last letter, and the words. Names are not kept here: a comment carries the writing device's
// key and the window shows who that is.
// A thread is one value, which an older app writes whole. So what became of an answer, and an
// answer itself, also stands by itself (`entries`, `<thread>/<device>-<when>`): of two people
// who answer, change or delete at once in one thread, neither undoes the other
use super::*;
use crate::now_ms;

pub const MAX_COMMENT: usize = 10_000;
const MAX_REPLIES: usize = 500;
const MAX_THREADS: usize = 5_000;
// of the words a comment is about, what is kept to show and to look for
const MAX_WORDS: usize = 300;
// the answers that stand by themselves
pub(super) const ALONE: &str = "entries";

/// A page's comments document: named from the page, the same on every device
pub fn comments_id(page: &DocId) -> DocId {
    let h = Sha256::digest([b"commonty pages comments v1/".as_slice(), page].concat());
    h[..16].try_into().unwrap()
}

// what people put under an answer: `<thread>/<answer>/<device>/<sign>`, each by itself, so an
// older app keeps them and shows none
pub(super) const SIGNS: &str = "reactions";
// different ones under one answer
const MAX_SIGNS: usize = 20;
const MAX_PEOPLE: usize = 50;

fn a_sign(s: &str) -> bool { !s.is_ascii() && s.chars().count() <= 16 && !s.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>' | '/')) }

// where "@name" stands in a text, not as the start of a longer name
fn names_in(text: &str, name: &str) -> bool {
    let at = format!("@{name}");
    text.match_indices(&at).any(|(i, _)| !text[i + at.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-'))
}
// the people a text names, `{ name: account }`: only those who stand in it
fn people_in(given: &Value, text: &str) -> Option<Value> {
    let all: serde_json::Map<String, Value> = given.as_object()?.iter()
        .filter(|(n, k)| !n.is_empty() && n.len() <= 64 && !n.contains(char::is_whitespace) && k.as_str().is_some_and(dates::a_person) && names_in(text, n))
        .take(MAX_PEOPLE).map(|(n, k)| (n.clone(), k.clone())).collect();
    (!all.is_empty()).then_some(Value::Object(all))
}

/// Somebody named a person in a comment
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Named {
    /// for good, whatever becomes of its words
    pub id: String,
    pub page: String,
    pub title: String,
    pub thread: String,
    pub text: String,
    /// the short name of the writer's device
    pub device: String,
    /// milliseconds
    pub at: u64,
}

// The engine writes nothing where the same stands already. Put there by somebody else it does not
// count (pages_whose.rs), so it is written as this device's own
fn write(d: &mut Doc, map: &str, key: &str, v: &Value) -> Result<(), commonty_pages_engine::Error> {
    if d.entries(map).get(key) == Some(v) { d.put_entry(map, key, &Value::Null)?; }
    d.put_entry(map, key, v)
}

// an answer's name: who wrote it and when
pub(super) fn name(r: &Value) -> Option<String> { Some(format!("{}-{}", r["device"].as_str()?, r["at"].as_u64()?)) }

// the answers as they are now. What stands by itself has the last word: an older app writes
// the thread as it read it
pub(super) fn answers(id: &str, t: &Value, alone: &BTreeMap<String, Value>) -> Vec<Value> {
    let mut all: Vec<Value> = t["replies"].as_array().into_iter().flatten().filter(|r| r.is_object()).cloned().collect();
    let from = format!("{id}/");
    let mut own: Vec<(&str, &Value)> = alone.range(from.clone()..).take_while(|(k, _)| k.starts_with(&from)).map(|(k, v)| (&k[from.len()..], v))
        .filter(|(k, v)| name(v).as_deref() == Some(*k)).collect();
    own.sort_by_key(|(k, v)| (v["at"].as_u64(), *k));
    for (k, v) in own {
        let at = all.iter().position(|r| name(r).as_deref() == Some(k));
        if v["gone"] == true { if let Some(i) = at { all.remove(i); } continue; }
        if v["text"].as_str().is_none_or(|t| t.is_empty() || t.len() > MAX_COMMENT) { continue; }
        match at {
            Some(i) => all[i] = v.clone(),
            None => { let i = all.iter().rposition(|r| r["at"].as_u64() <= v["at"].as_u64()).map_or(0, |i| i + 1); all.insert(i, v.clone()); }
        }
    }
    all
}

impl Pages {
    // the person's, from whichever device of theirs, also one that is gone
    fn my_devices(&self) -> HashSet<String> { self.own.iter().chain([&self.device]).map(hex_short).collect() }
    // whose page it is may take any comment off it
    fn owns(&self, page: &str) -> bool { !self.others && self.find(page).is_some_and(|(s, _)| s == PRIVATE) }

    /// The devices of the person's own account: what they wrote is "mine", also among other people's
    pub fn owned_by(&mut self, devices: Vec<DeviceKey>) { self.own.extend(devices); }

    /// The page a comments document belongs to, from this device's own sidebar
    pub(super) fn comments_of(&self, doc: &DocId) -> Option<String> {
        self.every_page().into_iter().map(|(p, _)| p).find(|p| unhex(p).is_some_and(|id| comments_id(&id) == *doc))
    }

    pub(super) fn comments_doc(&mut self, page: &str) -> Result<&mut Doc, String> {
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
        let (mine, owns) = (self.my_devices(), self.owns(&page));
        // (only what is from who it says)
        let whose::Counted { mut threads, alone, signs: put, .. } = self.counted(&page)?;
        let d = self.comments_doc(&page)?;
        let text = |a: &Value| -> Result<String, String> {
            let t = a["text"].as_str().ok_or("no text")?.trim().to_string();
            if t.is_empty() || t.len() > MAX_COMMENT { return Err("a comment is 1 to 10,000 characters".into()); }
            Ok(t)
        };
        let with_people = |mut r: Value| {
            let people = people_in(&a["people"], r["text"].as_str().unwrap_or_default());
            if let Some(m) = r.as_object_mut() { m.remove("people"); if let Some(p) = people { m.insert("people".into(), p); } }
            r
        };
        let out = if a["do"] == "comment_add" {
            if threads.len() >= MAX_THREADS { return Err("too many threads".into()); }
            let mut id = [0u8; 8];
            getrandom::getrandom(&mut id).map_err(err)?;
            let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
            let mut t = json!({ "id": id, "block": block, "resolved": false,
                "replies": [with_people(json!({ "device": device, "at": now_ms(), "text": text(a)? }))] });
            if let Some(on) = on { t["on"] = on; }
            d.put_entry("threads", &id, &t).map_err(err)?;
            json!({ "id": id })
        } else {
            let id = a["thread"].as_str().ok_or("no thread")?;
            let mut t = threads.remove(id).filter(Value::is_object).ok_or("no such thread")?;
            let mut all = answers(id, &t, &alone);
            if all.is_empty() { return Err("That comment was deleted".into()); }
            let one = |all: &[Value]| all.iter().position(|r| name(r).as_deref() == a["reply"].as_str()).ok_or("That comment was deleted");
            let is_mine = |r: &Value| r["device"].as_str().is_some_and(|x| mine.contains(x));
            if a["do"] == "comment_react" {
                let under = format!("{id}/{}/", name(&all[one(&all)?]).ok_or("no name")?);
                let sign = a["sign"].as_str().filter(|s| a_sign(s)).ok_or("not an emoji")?;
                let on = a["on"].as_bool().unwrap_or(true);
                let there: Vec<(String, Value)> = put.range(under.clone()..).take_while(|(k, _)| k.starts_with(&under)).map(|(k, v)| (k[under.len()..].to_string(), v.clone())).collect();
                let has = |mine_only: bool| there.iter().filter(|(_, v)| v["gone"] != true).filter_map(|(k, _)| k.split_once('/')).filter(|(who, _)| !mine_only || mine.contains(*who)).collect::<Vec<_>>();
                let puts: Vec<(String, Value)> = if on {
                    if has(true).iter().any(|(_, s)| *s == sign) { return Ok(json!({ "ok": true })); }
                    let kinds: HashSet<&str> = has(false).into_iter().map(|(_, s)| s).collect();
                    if kinds.len() >= MAX_SIGNS && !kinds.contains(sign) { return Err("That is as many different reactions as one comment can have".into()); }
                    vec![(format!("{under}{device}/{sign}"), json!({ "at": now_ms() }))]
                } else {
                    // from whichever of the person's devices it came
                    has(true).into_iter().filter(|(_, s)| *s == sign).map(|(who, s)| (format!("{under}{who}/{s}"), json!({ "gone": true }))).collect()
                };
                for (k, v) in &puts { write(d, SIGNS, k, v).map_err(err)?; }
                self.touched.push(comments_id(&pid));
                return Ok(json!({ "ok": true }));
            }
            match a["do"].as_str() {
                Some("comment_reply") => {
                    if all.len() >= MAX_REPLIES { return Err("that thread is full".into()); }
                    // (two within a millisecond have two names)
                    let last = all.iter().filter(|r| r["device"] == device).filter_map(|r| r["at"].as_u64()).max();
                    let r = with_people(json!({ "device": device, "at": now_ms().max(last.map_or(0, |l| l + 1)), "text": text(a)? }));
                    write(d, ALONE, &format!("{id}/{}", name(&r).ok_or("no name")?), &r).map_err(err)?;
                    all.push(r);
                }
                Some("comment_edit") => {
                    let i = one(&all)?;
                    let r = &mut all[i];
                    if !is_mine(r) { return Err("Only who wrote a comment can change it".into()); }
                    let text = text(a)?;
                    if r["text"] == text { return Ok(json!({ "ok": true })); }
                    r["text"] = json!(text);
                    r["edited"] = json!(now_ms());
                    *r = with_people(r.take());
                    write(d, ALONE, &format!("{id}/{}", name(r).ok_or("no name")?), r).map_err(err)?;
                }
                Some("comment_delete") => {
                    let r = all.remove(one(&all)?);
                    if !owns && !is_mine(&r) { return Err("Only who wrote a comment, or whose page it is, can delete it".into()); }
                    let gone = json!({ "device": r["device"], "at": r["at"], "gone": true });
                    write(d, ALONE, &format!("{id}/{}", name(&r).ok_or("no name")?), &gone).map_err(err)?;
                }
                Some("comment_resolve") => t["resolved"] = json!(a["resolved"].as_bool().unwrap_or(true)),
                _ => return Err("unknown comment action".into()),
            }
            if let Some(m) = t.as_object_mut() {
                // a thread without a word is shown by none; resolved, an older app shows no sign of
                // it at the line. (Answered meanwhile elsewhere it is there again, and open.)
                if all.is_empty() { m.remove("on"); m.insert("resolved".into(), json!(true)); m.insert("empty".into(), json!(true)); }
                else if m.remove("empty").is_some() && a["do"] != "comment_resolve" { m.insert("resolved".into(), json!(false)); }
                m.insert("replies".into(), json!(all));
            }
            d.put_entry("threads", id, &t).map_err(err)?;
            json!({ "ok": true })
        };
        self.touched.push(comments_id(&pid));
        Ok(out)
    }

    /// A comment written on the device with key `device`, come in here as from a sync:
    /// for the window's walk, which has no second device
    pub fn commented_elsewhere(&mut self, page: &str, device: DeviceKey, text: &str) -> Result<(), String> {
        let mut other = Pages::new(device);
        std::mem::swap(&mut other.sidebars, &mut self.sidebars);
        let done = other.comment(&json!({ "do": "comment_add", "page": page, "text": text }));
        std::mem::swap(&mut other.sidebars, &mut self.sidebars);
        done?;
        let d = self.comments_doc(page)?;
        let came = other.pages[&d.id()].missing_since(&d.version()).map_err(err)?;
        d.import(&came).map_err(err)
    }

    /// The page's comments with the lines they are on, for a file made of it: `said`. Those
    /// of the whole page, or of a line that is gone, stand before the first
    pub(super) fn with_comments(&mut self, page: &str, blocks: &mut Vec<Value>) -> Result<(), String> {
        let mut top = vec![];
        for t in self.comment_list(&json!({ "page": page }))?["threads"].as_array().into_iter().flatten() {
            match blocks.iter_mut().find(|b| b["id"].is_string() && b["id"] == t["block"]) {
                Some(b) => match b["said"].as_array_mut() { Some(l) => l.push(t.clone()), None => b["said"] = json!([t]) },
                None => top.push(t.clone()),
            }
        }
        if !top.is_empty() { blocks.insert(0, json!({ "type": "said", "text": "", "said": top })); }
        Ok(())
    }

    pub(super) fn comment_list(&mut self, a: &Value) -> Result<Value, String> {
        let page = a["page"].as_str().ok_or("no page")?.to_string();
        let (mine, owns) = (self.my_devices(), self.owns(&page));
        // by the name the window knows the line by
        let pid = unhex(&page);
        let back: HashMap<String, String> = self.alias.iter().filter(|((p, _), _)| pid == Some(*p)).map(|((_, k), v)| (v.clone(), k.clone())).collect();
        let whose::Counted { threads, alone, signs: put, .. } = self.counted(&page)?;
        let mut threads: Vec<Value> = threads.into_iter().filter_map(|(id, mut t)| {
            let all = answers(&id, &t, &alone);
            let m = t.as_object_mut().filter(|_| !all.is_empty())?;
            m.insert("replies".into(), json!(all));
            if m.remove("empty").is_some() { m.insert("resolved".into(), json!(false)); }
            Some(t)
        }).collect();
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
            let id = t["id"].as_str().unwrap_or_default().to_string();
            if let Some(k) = t["block"].as_str().and_then(|b| back.get(b)) { t["block"] = json!(k); }
            if let Some(rs) = t["replies"].as_array_mut() {
                for r in rs {
                    let me = r["device"].as_str().is_some_and(|d| mine.contains(d));
                    r["mine"] = json!(me);
                    let Some(n) = name(r) else { continue };
                    r["signs"] = json!(signs(&put, &format!("{id}/{n}/"), &mine));
                    // (what one may put a sign under, and what one may change)
                    r["key"] = json!(n);
                    if me || owns { r["name"] = json!(n); }
                }
            }
        }
        Ok(json!({ "threads": threads }))
    }

    /// The comments that name the account `me`, by other people, written or changed since
    pub(crate) fn who_named(&mut self, me: &str, since: u64) -> Vec<Named> {
        let (mine, among) = (self.my_devices(), self.judges());
        let mut out = vec![];
        for (_, node, _) in self.all_nodes() {
            let (page, title) = (node.page, node.title);
            if unhex(&page).is_none_or(|id| !self.pages.contains_key(&comments_id(&id))) { continue; }
            let Ok(c) = self.counted(&page) else { continue };
            let alone = c.alone;
            for (thread, t) in c.threads {
                for r in answers(&thread, &t, &alone) {
                    let (Some(n), Some(device), Some(text)) = (name(&r), r["device"].as_str(), r["text"].as_str()) else { continue };
                    let at = r["edited"].as_u64().or(r["at"].as_u64()).unwrap_or(0);
                    let is_named = r["people"].as_object().is_some_and(|p| p.iter().any(|(n, k)| k == me && names_in(text, n)));
                    // (told only of what is known to be from who it says)
                    if !is_named || at < since || mine.contains(device) || (among && !c.sure.contains(&format!("{thread}/{n}"))) { continue; }
                    out.push(Named { id: format!("{page}/{thread}/{n}"), page: page.clone(), title: title.clone(), thread: thread.clone(), text: text.chars().take(200).collect(), device: device.to_string(), at });
                }
            }
        }
        out.sort_by_key(|n| n.at);
        out
    }
}

// what stands under one answer, the first put there first: by which devices of others, and whether by this person
fn signs(all: &BTreeMap<String, Value>, under: &str, mine: &HashSet<String>) -> Vec<Value> {
    let mut by: BTreeMap<&str, (u64, Vec<&str>)> = BTreeMap::new();
    for (k, v) in all.range(under.to_string()..).take_while(|(k, _)| k.starts_with(under)) {
        let Some((who, sign)) = k[under.len()..].split_once('/').filter(|(w, s)| w.len() == 16 && a_sign(s)) else { continue };
        let (Some(at), false) = (v["at"].as_u64(), v["gone"] == true) else { continue };
        let e = by.entry(sign).or_insert((at, vec![]));
        e.0 = e.0.min(at);
        e.1.push(who);
    }
    let mut l: Vec<_> = by.into_iter().collect();
    l.sort_by_key(|(s, (at, _))| (*at, *s));
    l.into_iter().take(2 * MAX_SIGNS).map(|(s, (_, who))| json!({ "sign": s, "devices": who.iter().filter(|w| !mine.contains(**w)).collect::<Vec<_>>(), "mine": who.iter().any(|w| mine.contains(*w)) })).collect()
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

pub(super) fn hex_short(d: &DeviceKey) -> String {
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The devices other people wrote these comments on: the window knows whose they are
pub(super) fn devices(blocks: &[Value]) -> Vec<&str> {
    let mut out: Vec<&str> = replies(blocks).filter(|r| r["mine"] != true).filter_map(|r| r["device"].as_str()).collect();
    out.sort_unstable();
    out.dedup();
    out
}
fn replies(blocks: &[Value]) -> impl Iterator<Item = &Value> {
    blocks.iter().flat_map(|b| b["said"].as_array().into_iter().flatten()).flat_map(|t| t["replies"].as_array().into_iter().flatten())
}
/// Each comment with its writer's name: `names` has the window's, by device
pub(super) fn named(blocks: &mut [Value], names: &Value) {
    for t in blocks.iter_mut().filter_map(|b| b["said"].as_array_mut()).flatten() {
        for r in t["replies"].as_array_mut().into_iter().flatten() {
            let by = r["device"].as_str().and_then(|d| names[d].as_str()).unwrap_or(if r["mine"] == true { "You" } else { "Someone else" }).to_string();
            r["by"] = json!(by);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::tests::{first, pages};
    use crate::pages::tests::edit;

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

    fn replies(p: &mut Pages, page: &str) -> Vec<Value> {
        p.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"].as_array().unwrap().iter().flat_map(|t| t["replies"].as_array().unwrap().clone()).collect()
    }
    fn texts(p: &mut Pages, page: &str) -> Vec<String> { replies(p, page).iter().map(|r| format!("{}{}", r["text"].as_str().unwrap(), if r["edited"].is_u64() { " (edited)" } else { "" })).collect() }

    #[test]
    fn a_comment_changed_says_so_and_a_deleted_one_leaves_no_word() {
        let (mut p, page) = page();
        edit(&mut p, &page, json!([{ "do": "add_block", "after": null, "new": "n", "type": "text" }, { "do": "set_text", "block": "n", "text": "Paint the door" }]));
        let t = p.handle(&json!({ "do": "comment_add", "page": page, "block": "n", "from": 10, "to": 14, "text": "Blue?" })).unwrap()["id"].clone();
        p.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "Red" })).unwrap();
        let act = |p: &mut Pages, what: &str, i: usize, text: &str| { let r = replies(p, &page)[i]["name"].clone(); p.handle(&json!({ "do": what, "page": page, "thread": t, "reply": r, "text": text })) };
        act(&mut p, "comment_edit", 0, "Blue?").unwrap();
        assert_eq!(texts(&mut p, &page), ["Blue?", "Red"], "nothing was changed");
        act(&mut p, "comment_edit", 0, " Green? ").unwrap();
        assert_eq!(texts(&mut p, &page), ["Green? (edited)", "Red"]);
        assert!(act(&mut p, "comment_edit", 0, " ").is_err());
        let first = replies(&mut p, &page)[0]["name"].clone();
        act(&mut p, "comment_delete", 0, "").unwrap();
        assert_eq!(texts(&mut p, &page), ["Red"]);
        assert!(p.handle(&json!({ "do": "comment_edit", "page": page, "thread": t, "reply": first, "text": "x" })).is_err(), "it is gone");
        act(&mut p, "comment_delete", 0, "").unwrap();
        assert_eq!(p.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"], json!([]));
        assert!(p.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "x" })).is_err());
        let d = p.comments_doc(&page).unwrap();
        let kept = json!([d.entries("threads"), d.entries(ALONE)]).to_string();
        for word in ["Blue", "Green", "Red", "door"] { assert!(!kept.contains(word), "{kept}"); }
    }

    // only who wrote it changes it; who owns the page may take any off it
    #[test]
    fn whose_comment_it_is() {
        let (mut p, page) = page();
        let t = p.handle(&json!({ "do": "comment_add", "page": page, "text": "mine" })).unwrap()["id"].as_str().unwrap().to_string();
        let mut v = p.comments_doc(&page).unwrap().entries("threads")[&t].clone();
        v["replies"].as_array_mut().unwrap().push(json!({ "device": "aa", "at": 5, "text": "theirs" }));
        p.comments_doc(&page).unwrap().put_entry("threads", &t, &v).unwrap();
        let act = |what: &str| json!({ "do": what, "page": page, "thread": t, "reply": "aa-5", "text": "x" });
        assert!(p.handle(&act("comment_edit")).is_err());
        p.others = true;
        assert!(p.handle(&act("comment_delete")).is_err());
        let r = replies(&mut p, &page);
        assert_eq!((r[0]["name"].is_string(), &r[1]["name"]), (true, &Value::Null), "nothing is offered for theirs");
        p.others = false;
        p.handle(&act("comment_delete")).unwrap();
        assert_eq!(texts(&mut p, &page), ["mine"]);
    }

    fn signs_of(p: &mut Pages, page: &str) -> Vec<(String, usize, bool)> {
        replies(p, page)[0]["signs"].as_array().unwrap().iter().map(|s| (s["sign"].as_str().unwrap().to_string(), s["devices"].as_array().unwrap().len() + usize::from(s["mine"] == true), s["mine"] == true)).collect()
    }

    #[test]
    fn a_sign_put_under_a_comment_by_two_at_once() {
        use crate::pages::tests::two;
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let t = a.handle(&json!({ "do": "comment_add", "page": page, "text": "one" })).unwrap()["id"].clone();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let key = replies(&mut a, &page)[0]["key"].clone();
        let put = |p: &mut Pages, sign: &str, on: bool| p.handle(&json!({ "do": "comment_react", "page": page, "thread": t, "reply": key, "sign": sign, "on": on }));
        put(&mut a, "👍", true).unwrap();
        put(&mut a, "👍", true).unwrap();
        put(&mut b, "👍", true).unwrap();
        put(&mut b, "🎉", true).unwrap();
        let mut both = |a: &mut Pages, b: &mut Pages| { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); };
        both(&mut a, &mut b);
        // (two people here)
        for p in [&mut a, &mut b] {
            p.own.clear();
            let mut l = signs_of(p, &page);
            l.sort();
            assert_eq!(l.iter().map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>(), [("🎉", 1), ("👍", 2)]);
        }
        // one's own device is not among the others'
        let theirs = b.device;
        let up = |p: &mut Pages| replies(p, &page)[0]["signs"].as_array().unwrap().iter().find(|s| s["sign"] == "👍").cloned();
        assert_eq!(up(&mut a).unwrap(), json!({ "sign": "👍", "devices": [hex_short(&theirs)], "mine": true }));
        // of two devices of one person either takes the person's own away, wherever it was put
        a.own.insert(theirs);
        put(&mut a, "👍", false).unwrap();
        assert!(up(&mut a).is_none());
        both(&mut a, &mut b);
        assert!(up(&mut b).is_none());
        for bad in ["", "ok", "<b>", "👍/x", "👍 👍", &"👍".repeat(17)] { assert!(put(&mut a, bad, true).is_err(), "{bad}"); }
        assert!(a.handle(&json!({ "do": "comment_react", "page": page, "thread": t, "reply": "aa-1", "sign": "👍" })).is_err());
        for i in 0..MAX_SIGNS as u32 { let _ = put(&mut a, &char::from_u32(0x1F400 + i).unwrap().to_string(), true); }
        assert!(put(&mut a, "🚀", true).is_err(), "no more kinds than there is room for");
        // the comment gone, nothing of it is left to see
        a.handle(&json!({ "do": "comment_delete", "page": page, "thread": t, "reply": key })).unwrap();
        assert!(replies(&mut a, &page).is_empty());
    }

    #[test]
    fn who_is_named_is_told_of_it_once_it_is_there() {
        use crate::pages::tests::two;
        let (mut ma, mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let (ravi, lin) = ("ab".repeat(32), "cd".repeat(32));
        let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        crate::pages::tests::edit(&mut a, &page, json!([{ "do": "set_title", "title": "Trip" }]));
        let t = a.handle(&json!({ "do": "comment_add", "page": page, "text": "What does @ravi say?", "people": { "ravi": ravi, "lin": lin, "x y": ravi, "say": "no key" } })).unwrap()["id"].clone();
        a.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "not @ravine", "people": { "ravi": ravi } })).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        // (the person's own devices tell them nothing: the other here is somebody else's)
        b.own.clear();
        assert_eq!(replies(&mut b, &page)[0]["people"], json!({ "ravi": ravi }), "only who stands in the words");
        assert_eq!(replies(&mut b, &page)[1]["people"], Value::Null);
        let n = b.who_named(&ravi, 0);
        assert_eq!(n.len(), 1);
        assert_eq!((n[0].page.as_str(), n[0].title.as_str(), n[0].text.as_str(), json!(n[0].thread)), (page.as_str(), "Trip", "What does @ravi say?", t.clone()));
        assert!(b.who_named(&lin, 0).is_empty() && b.who_named(&ravi, n[0].at + 1).is_empty() && a.who_named(&ravi, 0).is_empty());
        // changed, it names who is in it then; deleted, nobody
        let key = replies(&mut a, &page)[0]["name"].clone();
        a.handle(&json!({ "do": "comment_edit", "page": page, "thread": t, "reply": key, "text": "What do we say?", "people": { "ravi": ravi } })).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        assert!(b.who_named(&ravi, 0).is_empty());
    }

    // A comment that names somebody, with signs under it, that the code of the released 0.14
    // and of main read, answered and saved. From `write_said`
    #[test]
    fn an_older_app_keeps_signs_and_names() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        for saved in [&include_bytes!("../tests/said-0.14.json")[..], include_bytes!("../tests/said-main.json")] {
            let (_, mb, files) = crate::pages::tests::two();
            for (n, b) in serde_json::from_slice::<BTreeMap<String, String>>(saved).unwrap() { files.borrow_mut().insert(n, STANDARD.decode(b).unwrap()); }
            let mut p = Pages::new(mb.device());
            p.pull(&mb).unwrap();
            let page = p.every_page()[0].0.clone();
            let r = replies(&mut p, &page);
            assert_eq!(r.iter().map(|r| r["text"].as_str().unwrap()).collect::<Vec<_>>(), ["What does @ravi say?", "Yes, @ravi", "answered there"]);
            for i in [0, 1] { assert_eq!(r[i]["people"], json!({ "ravi": "ab".repeat(32) })); }
            assert_eq!(signs_of(&mut p, &page).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["👍", "🎉"]);
        }
    }

    #[test]
    #[ignore = "writes the file the older apps are given"]
    fn write_said() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let (mut ma, _, files) = crate::pages::tests::two();
        let mut p = Pages::new(ma.device());
        let page = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let people = json!({ "ravi": "ab".repeat(32) });
        let t = p.handle(&json!({ "do": "comment_add", "page": page, "text": "What does @ravi say?", "people": people })).unwrap()["id"].clone();
        std::thread::sleep(std::time::Duration::from_millis(5));
        p.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "Yes, @ravi", "people": people })).unwrap();
        let key = replies(&mut p, &page)[0]["key"].clone();
        for s in ["👍", "🎉"] {
            std::thread::sleep(std::time::Duration::from_millis(5));
            p.handle(&json!({ "do": "comment_react", "page": page, "thread": t, "reply": key, "sign": s })).unwrap();
        }
        p.push(&mut ma).unwrap();
        let all: BTreeMap<String, String> = files.borrow().iter().map(|(n, b)| (n.clone(), STANDARD.encode(b))).collect();
        std::fs::write(std::env::var("SAID").unwrap(), serde_json::to_vec(&all).unwrap()).unwrap();
    }

    // two devices in one thread at once: every answer stays, a change and a deletion too
    #[test]
    fn at_once_in_one_thread() {
        use crate::pages::tests::two;
        let (mut ma, mut mb, _) = two();
        let (mut a, mut b) = (Pages::new(ma.device()), Pages::new(mb.device()));
        let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        let t = a.handle(&json!({ "do": "comment_add", "page": page, "text": "one" })).unwrap()["id"].clone();
        a.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "two" })).unwrap();
        a.push(&mut ma).unwrap();
        b.pull(&mb).unwrap();
        let mut both = |a: &mut Pages, b: &mut Pages| { a.push(&mut ma).unwrap(); b.push(&mut mb).unwrap(); a.pull(&ma).unwrap(); b.pull(&mb).unwrap(); };
        // (two of one device within a millisecond stand one apart: what is written now comes after both)
        std::thread::sleep(std::time::Duration::from_millis(5));
        a.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "from a" })).unwrap();
        b.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "from b" })).unwrap();
        both(&mut a, &mut b);
        for p in [&mut a, &mut b] { let mut l = texts(p, &page); l[2..].sort(); assert_eq!(l, ["one", "two", "from a", "from b"]); }
        let act = |p: &mut Pages, what: &str, of: &str| { let r = replies(p, &page).into_iter().find(|r| r["text"] == of).unwrap()["name"].clone(); p.handle(&json!({ "do": what, "page": page, "thread": t, "reply": r, "text": "new" })).unwrap(); };
        act(&mut a, "comment_edit", "one");
        act(&mut b, "comment_delete", "two");
        both(&mut a, &mut b);
        for p in [&mut a, &mut b] { let mut l = texts(p, &page); l[1..].sort(); assert_eq!(l, ["new (edited)", "from a", "from b"]); }
        // the last ones deleted here, one more answer there: the thread is open, with that answer
        for of in ["new", "from a", "from b"] { act(&mut a, "comment_delete", of); }
        b.handle(&json!({ "do": "comment_reply", "page": page, "thread": t, "text": "late" })).unwrap();
        both(&mut a, &mut b);
        for p in [&mut a, &mut b] {
            assert_eq!(texts(p, &page), ["late"]);
            assert_eq!(p.handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"][0]["resolved"], false);
        }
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
        use crate::pages::tests::{mem, public, World};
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

    #[test]
    fn a_web_page_has_the_comments_at_their_lines_when_asked() {
        let mut p = pages();
        let (page, b) = first(&mut p);
        edit(&mut p, &page, json!([{ "do": "set_text", "block": b, "text": "Paint the wall" }, { "do": "set_type", "block": b, "type": "bullet" }]));
        let on = p.handle(&json!({ "do": "comment_add", "page": page, "block": b, "from": 0, "to": 5, "text": "Which <b>?" })).unwrap()["id"].clone();
        p.handle(&json!({ "do": "comment_resolve", "page": page, "thread": on, "resolved": true })).unwrap();
        p.commented_elsewhere(&page, [9; 32], "All of it").unwrap();
        let mut ask = |a: Value| p.handle(&a).unwrap();
        let signs = ask(json!({ "do": "export_signs", "page": page, "format": "html", "comments": true }));
        let ravi = signs["devices"][0].as_str().unwrap().to_string();
        assert_eq!(signs["devices"].as_array().unwrap().len(), 1, "one's own is known");
        let html = |r: Value| r["text"].as_str().unwrap().to_string();
        let t = html(ask(json!({ "do": "export", "page": page, "format": "html", "comments": true, "names": { ravi: "Ravi & co" } })));
        let at = |w: &str| t.find(w).unwrap_or_else(|| panic!("no {w} in {t}"));
        assert!(at("Ravi &amp; co") < at("All of it") && at("All of it") < at("<li>Paint") && at("<li>Paint") < at("<i>Paint</i>") && at("Which &lt;b&gt;?") < at("Resolved") && at("Resolved") < at("</li>") && t.contains("<b>You</b> <small>20"));
        let without = html(ask(json!({ "do": "export", "page": page, "format": "html" })));
        assert!(!without.contains("All of it") && !without.contains("Which"));
    }
}

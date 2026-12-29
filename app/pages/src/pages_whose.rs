// Whose word an entry of a comments document is (docs/design/pages.md, Comments). A comment, a
// reaction and a mention name the device they are from; the change that brought them says which
// device it really was. It counts where both are one account's: a person changes and deletes from
// any device of theirs, also one taken off the account since. Where one of the two is nobody's
// that is known here the entry stays in sight, and nobody is told of it
use super::*;
use commonty_pages_core::update::peer_id;
use commonty_pages_engine::Put;

const THREADS: &str = "threads";

/// A page's comments as they count, at one version of them
#[derive(Clone, Default)]
pub(super) struct Counted {
    pub threads: BTreeMap<String, Value>,
    pub alone: BTreeMap<String, Value>,
    pub signs: BTreeMap<String, Value>,
    /// `<thread>/<answer>`: those known to be from who they say
    pub sure: HashSet<String>,
}
pub(super) struct Kept { version: Vec<u8>, counted: Counted }

/// Whose devices they are, and whose page: None while that is not known, "" nobody's
#[derive(Default, PartialEq)]
pub(super) struct People { devices: HashMap<DeviceKey, String>, owner: Option<String> }

#[derive(Clone, Copy, PartialEq)]
enum Word { Theirs, Unknown, Not }

// what an answer says: what an older app writes again with the thread is the same
fn said(r: &Value) -> (Option<String>, Value, Value, Option<u64>, bool) {
    (comments::name(r), r["text"].clone(), r["people"].clone(), r["edited"].as_u64(), r["gone"] == true)
}
fn answers_in(t: &Value) -> impl Iterator<Item = &Value> { t["replies"].as_array().into_iter().flatten() }

impl Pages {
    /// The devices of the people here, those taken off since too, each with its account: from
    /// the checked names log. `owner`: whose page it is, who may take any comment off it
    pub(crate) fn whose_are(&mut self, devices: HashMap<DeviceKey, String>, owner: Option<String>) {
        let now = People { devices, owner };
        if now != self.whose { self.whose = now; self.judged.clear(); }
    }

    /// Whether there are other people here
    pub(super) fn judges(&self) -> bool { !self.whose.devices.is_empty() }

    pub(super) fn counted(&mut self, page: &str) -> Result<Counted, String> {
        let d = self.comments_doc(page)?;
        let (id, version) = (d.id(), d.version());
        if let Some(k) = self.judged.get(&id).filter(|k| k.version == version) { return Ok(k.counted.clone()); }
        let d = self.comments_doc(page)?;
        let mut c = Counted { threads: d.entries(THREADS), alone: d.entries(comments::ALONE), signs: d.entries(comments::SIGNS), sure: HashSet::new() };
        // (among one's own devices there is nobody else)
        if self.judges() && !(c.threads.is_empty() && c.alone.is_empty()) {
            let puts = self.comments_doc(page)?.puts(&[THREADS, comments::ALONE, comments::SIGNS]).map_err(err)?;
            let short: HashMap<String, &str> = self.whose.devices.iter().map(|(k, a)| (comments::hex_short(k), a.as_str())).collect();
            let peers: HashMap<u64, &str> = self.whose.devices.iter().map(|(k, a)| (peer_id(k, &id), a.as_str())).collect();
            let owner = self.whose.owner.as_deref();
            judge(&mut c, &puts, |device, peer, gone| match (short.get(device), peers.get(&peer)) {
                (Some(a), Some(b)) if a == b => Word::Theirs,
                (_, Some(b)) if gone && owner == Some(b) => Word::Theirs,
                (Some(_), Some(_)) => if gone && owner.is_none() { Word::Unknown } else { Word::Not },
                _ => Word::Unknown,
            });
        }
        self.judged.insert(id, Kept { version, counted: c.clone() });
        Ok(c)
    }
}

fn judge(c: &mut Counted, puts: &[Put], word: impl Fn(&str, u64, bool) -> Word) {
    // the best word there is for each thing said: whoever wrote the thread anew after it wrote it too
    let mut best: HashMap<(String, String), Word> = HashMap::new();
    let mut hear = |thread: &str, r: &Value, peer: u64| {
        let now = r["device"].as_str().map_or(Word::Unknown, |d| word(d, peer, r["gone"] == true));
        let was = best.entry((thread.to_string(), json!(said(r)).to_string())).or_insert(now);
        if now == Word::Theirs || (now == Word::Unknown && *was == Word::Not) { *was = now; }
    };
    for p in puts {
        if p.map == THREADS { for r in answers_in(&p.value) { hear(&p.key, r, p.peer); } }
        else if p.map == comments::ALONE { if let Some((thread, _)) = p.key.split_once('/') { hear(thread, &p.value, p.peer); } }
    }
    // (one whose writing is cut off from the history is not known)
    let of = |thread: &str, r: &Value| best.get(&(thread.to_string(), json!(said(r)).to_string())).copied().unwrap_or(Word::Unknown);

    // what somebody else put over an entry leaves what stood there before
    let last = |map: &str, key: &str, holds: &dyn Fn(&Put) -> bool| puts.iter().rev().find(|p| p.map == map && p.key == key && holds(p)).map(|p| p.value.clone());
    for key in c.alone.keys().cloned().collect::<Vec<_>>() {
        let Some((thread, _)) = key.split_once('/') else { continue };
        if of(thread, &c.alone[&key]) != Word::Not { continue; }
        match last(comments::ALONE, &key, &|p| of(thread, &p.value) != Word::Not) { Some(v) => { c.alone.insert(key, v); } None => { c.alone.remove(&key); } }
    }
    for (thread, t) in c.threads.iter_mut() {
        if let Some(l) = t["replies"].as_array_mut() { l.retain(|r| of(thread, r) != Word::Not); }
        // (whoever wrote the thread anew left out or changed what was there: as it was last)
        let has: HashSet<String> = answers_in(t).filter_map(comments::name).collect();
        let mut lost: BTreeMap<(u64, String), Value> = BTreeMap::new();
        for p in puts.iter().filter(|p| p.map == THREADS && p.key == *thread) {
            for r in answers_in(&p.value).filter(|r| of(thread, r) == Word::Theirs) {
                if let Some(n) = comments::name(r).filter(|n| !has.contains(n) && changed_by_another(puts, thread, n, &of)) { lost.insert((r["at"].as_u64().unwrap_or(0), n), r.clone()); }
            }
        }
        if let Some(l) = t["replies"].as_array_mut() { if !lost.is_empty() { l.extend(lost.into_values()); l.sort_by_key(|r| r["at"].as_u64()); } }
    }
    let theirs = |key: &str, peer: u64| key.split('/').nth(2).map_or(Word::Unknown, |d| word(d, peer, false));
    let signs = std::mem::take(&mut c.signs);
    c.signs = signs.into_keys().filter_map(|k| { let v = last(comments::SIGNS, &k, &|p| theirs(&k, p.peer) != Word::Not)?; Some((k, v)) }).collect();
    let sure: Vec<String> = c.threads.iter().flat_map(|(id, t)| comments::answers(id, t, &c.alone).into_iter().filter(|r| of(id, r) == Word::Theirs).filter_map(|r| Some(format!("{id}/{}", comments::name(&r)?))).collect::<Vec<_>>()).collect();
    c.sure = sure.into_iter().collect();
}

// whether somebody else wrote other words under this answer's name
fn changed_by_another(puts: &[Put], thread: &str, name: &str, of: &impl Fn(&str, &Value) -> Word) -> bool {
    puts.iter().filter(|p| p.map == THREADS && p.key == thread).flat_map(|p| answers_in(&p.value)).any(|r| comments::name(r).as_deref() == Some(name) && of(thread, r) == Word::Not)
}

#[cfg(test)]
mod tests {
    use super::*;

    // three devices with the same page: ann's two and ravi's, everything each does in all of them
    struct Three { p: Vec<Pages>, page: String }
    const ANN: usize = 0;
    const ANNS: usize = 1;
    const RAVI: usize = 2;
    impl Three {
        fn new() -> Three {
            let mut a = Pages::new([1; 32]);
            let page = a.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
            let side = a.sidebars[PRIVATE].snapshot().unwrap();
            let p = [1u8, 2, 3].map(|n| {
                let mut p = Pages::new([n; 32]);
                p.sidebar(PRIVATE).unwrap().import(&side).unwrap();
                p.others = true;
                if n < 3 { p.owned_by(vec![[1; 32], [2; 32]]); }
                p
            }).into();
            let mut t = Three { p, page };
            t.know(&[(1, "aa"), (2, "aa"), (3, "bb")], Some(""));
            t
        }
        fn know(&mut self, all: &[(u8, &str)], owner: Option<&str>) {
            for p in &mut self.p { p.whose_are(all.iter().map(|(n, a)| ([*n; 32], a.to_string())).collect(), owner.map(str::to_string)); }
        }
        fn all(&mut self) {
            for from in 0..3 {
                let bytes = self.p[from].comments_doc(&self.page).unwrap().snapshot().unwrap();
                for to in 0..3 { if to != from { self.p[to].comments_doc(&self.page).unwrap().import(&bytes).unwrap(); } }
            }
        }
        fn does(&mut self, who: usize, a: Value) -> Value {
            let mut a = a;
            a["page"] = json!(self.page);
            let r = self.p[who].handle(&a).unwrap();
            self.all();
            r
        }
        // as a changed app writes it
        fn puts(&mut self, who: usize, map: &str, key: &str, v: Value) { self.p[who].comments_doc(&self.page).unwrap().put_entry(map, key, &v).unwrap(); self.all(); }
        fn seen(&mut self, who: usize) -> Vec<Value> { let page = self.page.clone(); self.p[who].handle(&json!({ "do": "comment_list", "page": page })).unwrap()["threads"].as_array().unwrap().clone() }
        fn texts(&mut self, who: usize) -> Vec<String> { self.seen(who).iter().flat_map(|t| answers_in(t).map(|r| r["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()).collect() }
        fn told(&mut self, who: usize, me: &str) -> Vec<String> { self.p[who].who_named(me, 0).into_iter().map(|n| n.text).collect() }
    }
    fn dev(n: u8) -> String { comments::hex_short(&[n; 32]) }
    const ME: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    #[test]
    fn only_a_persons_own_devices_write_in_their_name() {
        let mut t = Three::new();
        let id = t.does(ANN, json!({ "do": "comment_add", "text": "hers @me", "people": { "me": ME } }))["id"].as_str().unwrap().to_string();
        assert_eq!(t.told(RAVI, ME), ["hers @me"]);
        // a thread, an answer in the thread, an answer by itself, each named as from ann's device
        let forged = |at: u64, text: &str| json!({ "device": dev(1), "at": at, "text": text, "people": { "me": ME } });
        t.puts(RAVI, THREADS, "00ff", json!({ "id": "00ff", "replies": [forged(5, "a thread @me")] }));
        let mut v = t.p[RAVI].comments_doc(&t.page.clone()).unwrap().entries(THREADS)[&id].clone();
        v["replies"].as_array_mut().unwrap().push(forged(6, "in it @me"));
        t.puts(RAVI, THREADS, &id, v);
        t.puts(RAVI, comments::ALONE, &format!("{id}/{}-7", dev(1)), forged(7, "alone @me"));
        for who in 0..3 { assert_eq!((t.texts(who), t.told(who, ME).len()), (vec!["hers @me".to_string()], usize::from(who == RAVI)), "{who}"); }
        // his own words count, and hers from her other device
        t.does(RAVI, json!({ "do": "comment_reply", "thread": id, "text": "his" }));
        let key = t.seen(ANN)[0]["replies"][0]["key"].clone();
        t.does(ANNS, json!({ "do": "comment_edit", "thread": id, "reply": key, "text": "hers, changed" }));
        for who in 0..3 { assert_eq!(t.texts(who), ["hers, changed", "his"]); }
    }

    #[test]
    fn words_put_in_place_of_a_persons_own_do_not_stay() {
        let mut t = Three::new();
        let id = t.does(ANN, json!({ "do": "comment_add", "text": "first" }))["id"].as_str().unwrap().to_string();
        t.does(ANN, json!({ "do": "comment_reply", "thread": id, "text": "second" }));
        // over the one by itself and over the thread's own first one; and one said to be deleted
        let all = t.p[RAVI].comments_doc(&t.page.clone()).unwrap().entries(comments::ALONE);
        for (k, v) in all { let mut v = v.clone(); v["text"] = json!("not hers"); t.puts(RAVI, comments::ALONE, &k, v); }
        let mut v = t.p[RAVI].comments_doc(&t.page.clone()).unwrap().entries(THREADS)[&id].clone();
        for r in v["replies"].as_array_mut().unwrap() { r["text"] = json!("not hers"); }
        let first = v["replies"][0].clone();
        t.puts(RAVI, THREADS, &id, v);
        assert_eq!(t.texts(ANN), ["first", "second"]);
        t.puts(RAVI, comments::ALONE, &format!("{id}/{}", comments::name(&first).unwrap()), json!({ "device": first["device"], "at": first["at"], "gone": true }));
        assert_eq!(t.texts(ANN), ["first", "second"]);
        // the page's owner may take any off it
        t.know(&[(1, "aa"), (2, "aa"), (3, "bb")], Some("bb"));
        assert_eq!(t.texts(ANN), ["second"]);
    }

    #[test]
    fn a_reaction_counts_from_its_person_alone() {
        let mut t = Three::new();
        let id = t.does(ANN, json!({ "do": "comment_add", "text": "one" }))["id"].clone();
        let key = t.seen(ANN)[0]["replies"][0]["key"].clone();
        let under = format!("{}/{}", id.as_str().unwrap(), key.as_str().unwrap());
        t.puts(RAVI, comments::SIGNS, &format!("{under}/{}/🎉", dev(1)), json!({ "at": 5 }));
        t.does(ANN, json!({ "do": "comment_react", "thread": id, "reply": key, "sign": "👍" }));
        t.puts(RAVI, comments::SIGNS, &format!("{under}/{}/👍", dev(1)), json!({ "gone": true }));
        let signs = |t: &mut Three| t.seen(ANN)[0]["replies"][0]["signs"].as_array().unwrap().iter().map(|s| s["sign"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(signs(&mut t), ["👍"]);
        // taken back from another device of hers
        t.does(ANNS, json!({ "do": "comment_react", "thread": id, "reply": key, "sign": "👍", "on": false }));
        assert!(signs(&mut t).is_empty());
    }

    #[test]
    fn a_device_that_left_and_one_nobody_knows() {
        let mut t = Three::new();
        t.does(ANN, json!({ "do": "comment_add", "text": "from the old phone @me", "people": { "me": ME } }));
        // (taken off her account it is still hers: the names log keeps it)
        assert_eq!((t.texts(RAVI).len(), t.told(RAVI, ME).len()), (1, 1));
        t.know(&[(2, "aa"), (3, "bb")], Some(""));
        assert_eq!((t.texts(RAVI), t.told(RAVI, ME)), (vec!["from the old phone @me".to_string()], vec![]), "in sight, and nobody is told");
    }
}

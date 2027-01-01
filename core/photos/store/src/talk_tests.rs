use super::*;

const ANN: Key = [0xaa; 32];
const BEN: Key = [0xbb; 32];
const CAT: Key = [0xcc; 32];
const PHOTO: &str = "1111111111111111111111111111111111111111111111111111111111111111";

// an album every device here reaches: each file with who signed it, and the
// record's length then
#[derive(Clone, Default)]
struct Album { files: BTreeMap<String, (Vec<u8>, Key, u64)>, by: Key, at: u64, away: bool }
impl Place for Album {
    fn files(&self) -> Vec<(String, u64)> { self.files.iter().map(|(n, f)| (n.clone(), f.0.len() as u64)).collect() }
    fn version(&self, name: &str) -> Option<String> { self.files.get(name).map(|f| blake3::hash(&f.0).to_hex().to_string()) }
    fn signed(&self, name: &str) -> Option<(Key, u64)> { self.files.get(name).map(|f| (f.1, f.2)) }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        if self.away { return Err("no box answers".into()); }
        self.files.get(name).map(|f| f.0.clone()).ok_or_else(|| "not there".into())
    }
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.files.insert(name.into(), (bytes.to_vec(), self.by, self.at)); Ok(()) }
}

// one device of a member
#[derive(Default)]
struct Dev { me: Key, kept: Kept, waits: Vec<Act> }
impl Dev {
    fn new(me: Key) -> Dev { Dev { me, ..Default::default() } }
    // ann manages the album, ben did while the record was shorter than 5
    fn reads(&mut self, a: &Album) { read(a, &mut self.kept, &mut |k, at| *k == ANN || (*k == BEN && at < 5)); }
    fn sends(&mut self, a: &mut Album) -> Result<bool, String> {
        a.by = self.me;
        let r = send(a, &self.kept, &self.me, &self.waits);
        if r.is_ok() { self.waits.clear(); }
        self.reads(a);
        r
    }
    fn says(&mut self, n: u8, text: &str) -> String {
        let id = hex::encode([n; 16]);
        self.waits.push(Act::Say { id: id.clone(), on: PHOTO.into(), text: text.into(), at: 100 + i64::from(n) });
        id
    }
    fn talk(&self) -> Talk { talk(&self.kept, &self.me, &self.waits, 1_000) }
    fn texts(&self) -> Vec<String> { self.talk().lines.into_iter().map(|l| l.text).collect() }
}
fn file(k: &Key) -> String { format!("talk/{}", hex::encode(k)) }

#[test]
fn only_a_members_own_file_speaks_for_them() {
    let (mut a, mut ann, mut ben) = (Album::default(), Dev::new(ANN), Dev::new(BEN));
    ann.says(1, "hers");
    ann.sends(&mut a).unwrap();
    // ben's app writes a file in cat's name
    a.by = BEN;
    let mut forged = Said::default();
    forged.does(&Act::Say { id: hex::encode([9; 16]), on: String::new(), text: "not cat's".into(), at: 5 });
    forged.does(&Act::Like { on: PHOTO.into(), yes: true, at: 5 });
    a.put(&file(&CAT), &serde_json::to_vec(&forged).unwrap()).unwrap();
    for d in [&mut ann, &mut ben] {
        d.reads(&a);
        assert_eq!(d.texts(), ["hers"]);
        assert!(d.talk().likes.is_empty());
    }
    assert_eq!(ben.talk().lines[0].by, hex::encode(ANN));
}

#[test]
fn words_written_over_taken_away_or_put_back_to_older_ones_stay_as_they_were() {
    let (mut a, mut ann, mut cat) = (Album::default(), Dev::new(ANN), Dev::new(CAT));
    let id = ann.says(1, "first");
    ann.sends(&mut a).unwrap();
    let old = a.files[&file(&ANN)].clone();
    ann.waits = vec![Act::Back { id }];
    ann.says(2, "second");
    ann.sends(&mut a).unwrap();
    cat.reads(&a);
    assert_eq!(cat.texts(), ["second"]);
    let good = a.files[&file(&ANN)].clone();
    for spoil in [None, Some((b"{\"notes\":{}}".to_vec(), BEN, 1)), Some((good.0.clone(), BEN, 1)), Some(old)] {
        match spoil { Some(f) => { a.files.insert(file(&ANN), f); } None => { a.files.remove(&file(&ANN)); } }
        cat.reads(&a);
        assert_eq!(cat.texts(), ["second"]);
        // her own device puts it back, for who never saw it too
        ann.reads(&a);
        assert!(ann.kept.lacks(&ANN));
        assert!(ann.sends(&mut a).unwrap());
        assert!(!ann.kept.lacks(&ANN));
        let mut new = Dev::new(BEN);
        new.reads(&a);
        assert_eq!(new.texts(), ["second"]);
    }
    // and nothing is written where nothing lacks
    assert!(!ann.sends(&mut a).unwrap());
}

#[test]
fn two_devices_at_once_lose_nothing_and_what_was_taken_back_stays_so() {
    let (mut a, mut one, mut two) = (Album::default(), Dev::new(ANN), Dev::new(ANN));
    let id = one.says(1, "here");
    one.sends(&mut a).unwrap();
    two.reads(&a);
    // both away: one takes it back and says another, two changes it, and likes
    one.waits = vec![Act::Back { id: id.clone() }];
    one.says(3, "from one");
    two.waits = vec![Act::Change { id: id.clone(), text: "changed".into(), at: 500 }, Act::Like { on: PHOTO.into(), yes: true, at: 500 }];
    two.says(4, "from two");
    assert_eq!(two.texts(), ["changed", "from two"]);
    one.sends(&mut a).unwrap();
    two.sends(&mut a).unwrap();
    one.reads(&a);
    for d in [&one, &two] {
        assert_eq!(d.texts(), ["from one", "from two"]);
        assert_eq!(d.talk().likes[PHOTO].len(), 1);
    }
    // the answer to a first try was lost, and the same is sent again after
    // the other device took it back
    let again = one.says(5, "twice");
    let waits = one.waits.clone();
    one.sends(&mut a).unwrap();
    two.waits = vec![Act::Back { id: again }];
    two.sends(&mut a).unwrap();
    one.waits = waits;
    one.sends(&mut a).unwrap();
    assert_eq!(one.texts(), ["from one", "from two"]);
}

#[test]
fn a_like_is_as_it_was_last_pressed() {
    let like = |yes, at| Act::Like { on: PHOTO.into(), yes, at };
    let (mut a, mut one, mut two) = (Album::default(), Dev::new(ANN), Dev::new(ANN));
    one.waits = vec![like(true, 10)];
    one.sends(&mut a).unwrap();
    two.waits = vec![like(true, 20), like(false, 30)];
    two.sends(&mut a).unwrap();
    one.waits = vec![like(true, 25)];
    one.sends(&mut a).unwrap();
    two.reads(&a);
    assert!(one.talk().likes.is_empty() && two.talk().likes.is_empty());
}

#[test]
fn who_manages_takes_any_comment_out_and_nobody_else_does() {
    let (mut a, mut ann, mut ben, mut cat) = (Album { at: 7, ..Default::default() }, Dev::new(ANN), Dev::new(BEN), Dev::new(CAT));
    let (x, y) = (cat.says(1, "one"), cat.says(2, "two"));
    cat.sends(&mut a).unwrap();
    let out = |id: &str| Act::Out { by: hex::encode(CAT), id: id.into(), at: 200 };
    ben.reads(&a);
    ben.waits = vec![out(&x)];
    ben.sends(&mut a).unwrap();
    for d in [&mut ann, &mut ben, &mut cat] { d.reads(&a); assert_eq!(d.texts(), ["one", "two"]); }
    ann.waits = vec![out(&x)];
    assert_eq!(ann.texts(), ["two"], "at once on the device");
    ann.sends(&mut a).unwrap();
    cat.waits = vec![Act::Change { id: x, text: "again".into(), at: 900 }];
    cat.sends(&mut a).unwrap();
    for d in [&mut ann, &mut ben, &mut cat] { d.reads(&a); assert_eq!(d.texts(), ["two"]); }
    // one taken out while he managed stays out after
    a.at = 3;
    a.files.remove(&format!("talk-off/{}", hex::encode(BEN)));
    ben.waits = vec![out(&y)];
    ben.sends(&mut a).unwrap();
    a.at = 9;
    let id = ben.says(6, "his");
    ben.sends(&mut a).unwrap();
    let mut new = Dev::new(ANN);
    new.reads(&a);
    assert_eq!(new.texts(), ["his"]);
    assert_eq!(new.talk().lines[0].id, id);
}

#[test]
fn a_box_that_does_not_answer_or_a_file_that_does_not_read_is_never_written_over() {
    let (mut a, mut ann) = (Album::default(), Dev::new(ANN));
    ann.says(1, "there");
    ann.sends(&mut a).unwrap();
    // a new device of hers, which has nothing of it yet
    let mut new = Dev::new(ANN);
    new.says(2, "new");
    a.away = true;
    let before = a.files.clone();
    assert!(new.sends(&mut a).is_err());
    assert_eq!(a.files, before);
    assert_eq!(new.texts(), ["new"], "it waits");
    a.away = false;
    new.sends(&mut a).unwrap();
    assert_eq!(new.texts(), ["there", "new"]);
    a.files.get_mut(&file(&ANN)).unwrap().0 = b"something newer".to_vec();
    new.says(3, "more");
    assert!(new.sends(&mut a).is_err());
    assert_eq!(a.files[&file(&ANN)].0, b"something newer");
    assert_eq!(new.texts(), ["there", "new", "more"]);
}

#[test]
fn what_a_newer_app_keeps_in_a_file_stays() {
    let (mut a, mut ann) = (Album { by: ANN, ..Default::default() }, Dev::new(ANN));
    let id = hex::encode([1u8; 16]);
    let newer = format!(r#"{{"likes":{{"":{{"at":5,"how":"heart"}}}},"notes":{{"{id}":{{"on":"","text":"hi","at":5,"to":"ben"}}}},"seen":9}}"#);
    a.put(&file(&ANN), newer.as_bytes()).unwrap();
    ann.reads(&a);
    ann.says(2, "older app");
    ann.waits.push(Act::Change { id: id.clone(), text: "hello".into(), at: 50 });
    ann.sends(&mut a).unwrap();
    let v: Value = serde_json::from_slice(&a.files[&file(&ANN)].0).unwrap();
    assert_eq!((&v["seen"], &v["notes"][&id]["to"], &v["notes"][&id]["text"], &v["likes"][""]["how"]), (&9.into(), &"ben".into(), &"hello".into(), &"heart".into()));
}

#[test]
fn a_hostile_file_shows_nothing_it_should_not() {
    let long = "x".repeat(MOST_TEXT * 2);
    let notes = [("not an id", PHOTO, "a"), (&*"1".repeat(32), "../x", "b"), (&*"2".repeat(32), PHOTO, " \u{202e}\u{7} "), (&*"3".repeat(32), PHOTO, &*long)];
    let notes: serde_json::Map<String, Value> = notes.iter().map(|(id, on, t)| (id.to_string(), serde_json::json!({ "on": on, "text": t, "at": i64::MAX }))).collect();
    let mut a = Album { by: BEN, ..Default::default() };
    a.put(&file(&BEN), &serde_json::to_vec(&serde_json::json!({ "notes": notes, "likes": { "../x": { "at": 1 } } })).unwrap()).unwrap();
    a.put("talk/../etc", b"{}").unwrap();
    let mut ann = Dev::new(ANN);
    ann.reads(&a);
    let t = ann.talk();
    assert_eq!((t.lines.len(), t.lines[0].text.chars().count(), t.lines[0].at, t.likes.len()), (1, MOST_TEXT, 1_000, 0));
    // one too large to be read is passed over
    a.files.insert(file(&CAT), (vec![b' '; MOST_BYTES as usize + 1], CAT, 1));
    ann.reads(&a);
    assert!(!ann.kept.said.contains_key(&hex::encode(CAT)));
}

// whichever way round and however often copies meet, they say the same
#[test]
fn joining_is_the_same_in_any_order() {
    let mut seed = 7u64;
    let mut next = |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
    for _ in 0..300 {
        let copies: Vec<Said> = (0..3).map(|_| {
            let mut s = Said::default();
            for _ in 0..next(8) {
                let id = hex::encode([next(3) as u8; 16]);
                let at = next(4) as i64;
                s.does(&match next(4) {
                    0 => Act::Like { on: String::new(), yes: next(2) == 0, at },
                    1 => Act::Say { id, on: String::new(), text: next(3).to_string(), at: 0 },
                    2 => Act::Change { id, text: next(3).to_string(), at },
                    _ => Act::Back { id },
                });
            }
            s
        }).collect();
        let joined = |order: &[usize]| { let mut s = Said::default(); for i in order { s.join(&copies[*i]); } s };
        let all = joined(&[0, 1, 2]);
        for order in [&[2, 1, 0][..], &[1, 0, 2, 1, 0], &[2, 0, 1, 1]] { assert_eq!(joined(order), all); }
    }
}

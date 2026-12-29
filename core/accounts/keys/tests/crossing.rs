// Two readings of a shared space at once, whose answers cross: the one that
// is late is no fork, and one older than what was known as it was asked is.
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::content::{BoxStore, Content};
use commonty_accounts_keys::KeyRing;
use commonty_accounts_testing::{key, retaining_store, world, World};
use commonty_accounts_worker::content::{Namespace, Read, Receipt, View};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// The users service; the next answer to one path can be held on its way, and
/// a reading answered with a head of the test's choice, well signed
#[derive(Clone)]
struct Line {
    real: Local,
    owner: Key,
    hold: Arc<Mutex<Option<Hold>>>,
    says: Arc<Mutex<Option<Receipt>>>,
}
type Hold = (&'static str, Sender<()>, Receiver<()>);

impl Transport for Line {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let mut a = self.real.call(method, path, body)?;
        if path == "/v1/content/read" {
            if let Some(r) = self.says.lock().unwrap().take() {
                let read: Read = serde_json::from_slice(body).unwrap();
                let mut v: View = serde_json::from_slice(&a.body).unwrap();
                v.receipt = Some(r);
                v.signature = hex::encode(Speaker::sign(&key(77), &v.bytes(&self.owner, &read)));
                a.body = serde_json::to_vec(&v).unwrap();
            }
        }
        let held = {
            let mut h = self.hold.lock().unwrap();
            if h.as_ref().is_some_and(|h| h.0 == path) { h.take() } else { None }
        };
        if let Some((_, answered, go)) = held {
            answered.send(()).unwrap();
            go.recv().unwrap();
        }
        Ok(a)
    }
}

struct Space {
    w: Arc<World>,
    line: Line,
    ring: KeyRing,
    boxes: Vec<BoxStore>,
    namespace: Namespace,
}

impl Space {
    fn new() -> Space {
        let w = Arc::new(world());
        let line = Line { real: w.local.clone(), owner: w.fleet, hold: Default::default(), says: Default::default() };
        let mut ring = KeyRing::new(w.fleet, w.david, Arc::new(key(2)));
        ring.publish(&w.local).unwrap();
        let boxes = (1..=3).map(|i| BoxStore { home: Some(i as u64), region: Some(1), disk: [i; 32], store: retaining_store(&w, 1 << 20) }).collect();
        let namespace = Namespace { record: hex::encode(w.record), service: "files".into(), thing: hex::encode([7; 32]) };
        Space { w, line, ring, boxes, namespace }
    }

    fn device(&self) -> Users {
        let u = Users::new(Box::new(self.line.clone()), self.w.fleet, self.w.admins.clone());
        u.set_names_key(Some(Speaker::public(&key(77))));
        u
    }

    // a file more in it, written by `u`
    fn write(&mut self, u: &Users, name: &str) -> Receipt {
        self.ring.sync(u, &self.line, &self.w.record).unwrap();
        let way = key(2);
        let mut c = Content::open(u, &self.line, self.w.david, &way, &mut self.ring, self.namespace.clone(), &self.boxes).unwrap();
        c.put(name, name.as_bytes(), 1).unwrap();
        c.commit().unwrap()
    }

    fn read(&self, u: &Users) -> Result<Option<Receipt>, String> {
        u.content_read(&self.namespace, &self.w.david, &key(2))
    }

    // `u` reads; its answer is given, and comes after `meanwhile`
    fn read_crossed(&mut self, u: &Users, says: Option<Receipt>, meanwhile: impl FnOnce(&mut Space)) -> Result<Option<Receipt>, String> {
        let ((answered, when), (go, may)) = (channel(), channel());
        *self.line.says.lock().unwrap() = says;
        *self.line.hold.lock().unwrap() = Some(("/v1/content/read", answered, may));
        let (namespace, david) = (self.namespace.clone(), self.w.david);
        let hold = self.line.hold.clone();
        std::thread::scope(|s| {
            // (goes with this, so nobody waits for what failed here)
            let go = go;
            let late = s.spawn(move || {
                let r = u.content_read(&namespace, &david, &key(2));
                hold.lock().unwrap().take();
                r
            });
            when.recv().unwrap();
            meanwhile(self);
            go.send(()).unwrap();
            late.join().unwrap()
        })
    }
}

// a head of the same writer's, well signed by all, that never was
fn another(s: &Space, of: &Receipt, ciphertext: u8) -> Receipt {
    let mut r = of.clone();
    r.request.version.ciphertext = hex::encode([ciphertext; 32]);
    r.request.signature = hex::encode(Speaker::sign(&key(2), &r.request.bytes(&s.w.fleet)));
    r.signature = hex::encode(Speaker::sign(&key(77), &r.bytes(&s.w.fleet)));
    r
}

#[test]
fn a_reading_that_is_late_uses_what_another_brought_meanwhile() {
    let mut s = Space::new();
    let (writer, u) = (s.device(), s.device());
    // nothing there as it was asked, and one there by now
    let mut first = None;
    let got = s.read_crossed(&u, None, |s| {
        first = Some(s.write(&writer, "a.txt"));
        assert_eq!(s.read(&u).unwrap(), first);
    });
    assert_eq!(got.unwrap(), first);
    // one there, and by now the next, or one some way after it
    for names in [&["b.txt"][..], &["c.txt", "d.txt", "e.txt"]] {
        let mut last = None;
        let got = s.read_crossed(&u, None, |s| {
            for n in names {
                last = Some(s.write(&writer, n));
            }
            assert_eq!(s.read(&u).unwrap(), last);
        });
        assert_eq!(got.unwrap(), last);
        assert_eq!(u.content_seen(), Vec::from_iter(last));
    }
}

#[test]
fn a_commit_whose_answer_is_late_was_made() {
    let mut s = Space::new();
    let (writer, u) = (s.device(), s.device());
    s.write(&writer, "a.txt");
    let ((answered, when), (go, may)) = (channel(), channel());
    let ring = KeyRing::load_saved(s.w.fleet, s.w.david, Arc::new(key(2)), &s.ring.save()).unwrap();
    let mut other = Space { w: s.w.clone(), line: s.line.clone(), ring, boxes: s.boxes.clone(), namespace: s.namespace.clone() };
    std::thread::scope(|t| {
        *s.line.hold.lock().unwrap() = Some(("/v1/content/commit", answered, may));
        let go = go;
        let late = t.spawn(|| s.write(&u, "b.txt"));
        when.recv().unwrap();
        let next = other.write(&writer, "c.txt");
        assert_eq!(other.read(&u).unwrap().as_ref(), Some(&next));
        go.send(()).unwrap();
        let mine = late.join().unwrap();
        assert_eq!(next.request.previous, mine.request.version.ciphertext);
        assert_eq!(u.content_seen(), [next]);
    });
}

#[test]
fn a_reading_older_than_what_was_known_as_it_was_asked_is_refused() {
    let mut s = Space::new();
    let (writer, u) = (s.device(), s.device());
    let old = s.write(&writer, "a.txt");
    let known = s.write(&writer, "b.txt");
    assert_eq!(s.read(&u).unwrap().as_ref(), Some(&known));
    *s.line.says.lock().unwrap() = Some(old.clone());
    assert!(s.read(&u).unwrap_err().contains("rolled back or forked"));
    // also where another reading brought a newer one meanwhile
    let mut next = None;
    let got = s.read_crossed(&u, Some(old), |s| {
        next = Some(s.write(&writer, "c.txt"));
        assert_eq!(s.read(&u).unwrap(), next);
    });
    assert!(got.unwrap_err().contains("rolled back or forked"));
    assert_eq!(u.content_seen(), Vec::from_iter(next));
}

#[test]
fn a_late_reading_of_another_history_is_a_fork() {
    let mut s = Space::new();
    let (writer, u) = (s.device(), s.device());
    let known = s.write(&writer, "a.txt");
    assert_eq!(s.read(&u).unwrap().as_ref(), Some(&known));
    // at the place known as it was asked, at the newest one's, and before it
    for (says, after) in [(0, 1), (1, 1), (1, 2)] {
        let fresh = s.device();
        let start = s.read(&u).unwrap().unwrap();
        let mut heads = vec![start.clone()];
        for i in 0..after {
            // what the forged one is made from is there before it is said
            heads.push(s.write(&writer, &format!("{says}{after}{i}.txt")));
        }
        // a device that knew only the start as it asked
        fresh.remember_content(std::slice::from_ref(&start)).unwrap();
        let forged = another(&s, &heads[says], 99);
        let newest = heads.last().cloned();
        let got = s.read_crossed(&fresh, Some(forged), |s| assert_eq!(s.read(&fresh).unwrap(), newest));
        assert!(got.unwrap_err().contains("rolled back or forked"), "{says} of {after}");
        assert_eq!(fresh.content_seen(), Vec::from_iter(newest));
    }
}

use super::*;
use crate::vectors::small;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The storage two devices of one person share
#[derive(Default)]
struct Mem {
    of: Mutex<BTreeMap<String, Vec<u8>>>,
    fails: AtomicBool,
}

impl Blobs for Mem {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> {
        self.of.lock().unwrap().get(n).cloned().ok_or("not there".into())
    }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> {
        if self.fails.load(Ordering::SeqCst) {
            return Err("full".into());
        }
        self.of.lock().unwrap().insert(n.into(), b.to_vec());
        Ok(())
    }
    fn delete(&self, n: &str) -> Result<(), String> {
        self.of.lock().unwrap().remove(n);
        Ok(())
    }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.of.lock().unwrap().iter().filter(|(n, _)| n.starts_with(p)).map(|(n, b)| (n.clone(), b.len().to_string())).collect())
    }
    fn age(&self) -> Option<i64> {
        Some(0)
    }
}

const MODEL: Model = Model { id: [7; 8], wide: 4 };
const AT: &str = "photos/l";

fn id(n: u16) -> Id {
    let mut id = [0; 32];
    id[..2].copy_from_slice(&n.to_be_bytes());
    id
}
fn look(of: [f32; 4]) -> Small {
    small(&of).unwrap()
}
fn row(n: u16, state: u64, of: [f32; 4]) -> Row {
    Row { id: id(n), state, looks: vec![look(of)] }
}
fn any(n: u16) -> Row {
    row(n, 0, [1.0, f32::from(n) / 100.0, 0.0, 0.0])
}
fn found(i: &Index, of: [f32; 4]) -> Vec<Id> {
    i.near(&look(of), 0.5, 2).into_iter().map(|(id, _)| id).collect()
}
fn holds(b: &Mem, id: &Id) -> bool {
    b.of.lock().unwrap().values().any(|f| f.windows(32).any(|w| w == id))
}

#[test]
fn another_device_finds_what_one_looked_at_the_nearest_first() {
    let b = Mem::default();
    let mut one = Index::new(AT, MODEL);
    let mut video = row(3, 0, [0.0, 0.0, 1.0, 0.0]);
    video.looks.push(look([1.0, 0.05, 0.0, 0.0]));
    one.write(&b, &[row(1, 0, [1.0, 0.0, 0.0, 0.0]), row(2, 0, [1.0, 0.5, 0.0, 0.0]), video, row(4, 0, [0.0, 1.0, 0.0, 0.0])]).unwrap();
    let mut two = Index::new(AT, MODEL);
    assert!(two.renew(&b).unwrap() && !two.renew(&b).unwrap());
    for i in [&one, &two] {
        assert_eq!(i.len(), 4);
        // a video is there once, as near as the nearest of its pictures; what
        // is not near is left out
        assert_eq!(found(i, [1.0, 0.0, 0.0, 0.0]), [id(1), id(3), id(2)]);
        assert_eq!(found(i, [0.0, 0.0, 1.0, 0.0]), [id(3)]);
    }
    assert!(two.has(&id(1), 0) && !two.has(&id(1), 1) && !two.has(&id(9), 0));
}

#[test]
fn a_hidden_or_deleted_picture_leaves_nothing_in_any_file() {
    let b = Mem::default();
    let (mut one, mut two) = (Index::new(AT, MODEL), Index::new(AT, MODEL));
    // both devices looked at 1, before they knew of each other
    one.write(&b, &[any(1), any(2)]).unwrap();
    two.write(&b, &[any(1), any(3)]).unwrap();
    one.renew(&b).unwrap();
    assert_eq!(one.len(), 3);
    assert_eq!(one.sweep(&b, &|i, _| *i != id(1)).unwrap(), 2);
    assert!(!holds(&b, &id(1)) && holds(&b, &id(2)) && holds(&b, &id(3)));
    assert!(!one.has(&id(1), 0) && one.has(&id(2), 0) && one.has(&id(3), 0));
    assert_eq!(found(&one, [1.0, 0.0, 0.0, 0.0]), [id(2), id(3)]);
    two.renew(&b).unwrap();
    assert!(!two.has(&id(1), 0) && two.len() == 2);
    // the last of a file takes the file with it
    one.sweep(&b, &|_, _| false).unwrap();
    assert!(b.of.lock().unwrap().is_empty() && one.is_empty());
}

#[test]
fn a_sweep_that_failed_is_done_by_the_next() {
    let b = Mem::default();
    let mut i = Index::new(AT, MODEL);
    i.write(&b, &[any(1), any(2)]).unwrap();
    b.fails.store(true, Ordering::SeqCst);
    assert!(i.sweep(&b, &|i, _| *i != id(1)).is_err());
    assert!(!found(&i, [1.0, 0.0, 0.0, 0.0]).contains(&id(1)), "not found any more, whatever storage does");
    assert!(holds(&b, &id(2)), "nothing else is lost");
    b.fails.store(false, Ordering::SeqCst);
    i.renew(&b).unwrap();
    assert_eq!(i.sweep(&b, &|i, _| *i != id(1)).unwrap(), 1);
    assert!(!holds(&b, &id(1)) && i.has(&id(2), 0));
}

#[test]
fn a_changed_picture_is_looked_at_again_and_found_as_it_is() {
    let b = Mem::default();
    let mut i = Index::new(AT, MODEL);
    i.write(&b, &[row(1, 0, [1.0, 0.0, 0.0, 0.0])]).unwrap();
    assert!(!i.has(&id(1), 5));
    i.sweep(&b, &|_, state| state == 5).unwrap();
    i.write(&b, &[row(1, 5, [0.0, 1.0, 0.0, 0.0])]).unwrap();
    assert!(i.has(&id(1), 5) && found(&i, [1.0, 0.0, 0.0, 0.0]).is_empty());
    assert_eq!(found(&i, [0.0, 1.0, 0.0, 0.0]), [id(1)]);
}

#[test]
fn a_picture_two_devices_looked_at_is_kept_when_either_file_goes() {
    let b = Mem::default();
    Index::new(AT, MODEL).write(&b, &[any(1), any(2)]).unwrap();
    Index::new(AT, MODEL).write(&b, &[any(1), any(3)]).unwrap();
    let names: Vec<String> = b.of.lock().unwrap().keys().cloned().collect();
    for n in names {
        let mut i = Index::new(AT, MODEL);
        i.renew(&b).unwrap();
        let kept = b.of.lock().unwrap().remove(&n).unwrap();
        i.renew(&b).unwrap();
        assert!(i.has(&id(1), 0) && i.len() == 2, "without {n}");
        b.of.lock().unwrap().insert(n, kept);
    }
}

#[test]
fn another_models_numbers_are_never_compared() {
    let b = Mem::default();
    let other = Model { id: [8; 8], wide: 4 };
    Index::new(AT, other).write(&b, &[any(1)]).unwrap();
    let mut i = Index::new(AT, MODEL);
    i.renew(&b).unwrap();
    assert!(i.is_empty());
    // nor where a file of it lies among this one's
    let file = b.of.lock().unwrap().values().next().unwrap().clone();
    b.put(&format!("{AT}/{}/x", hex::encode(MODEL.id)), &file).unwrap();
    i.renew(&b).unwrap();
    assert!(i.is_empty());
    i.write(&b, &[any(2)]).unwrap();
    // an app removes what came before it, and never a model it does not know
    assert_eq!(retired(&b, AT, &[]).unwrap(), 0);
    assert_eq!(retired(&b, AT, &[[8; 8]]).unwrap(), 1);
    i.renew(&b).unwrap();
    assert!(i.has(&id(2), 0));
    clear(&b, AT).unwrap();
    assert!(b.of.lock().unwrap().is_empty());
}

#[test]
fn a_damaged_file_is_left_out_and_a_later_versions_is_left_alone() {
    let b = Mem::default();
    let mut i = Index::new(AT, MODEL);
    i.write(&b, &[any(1), any(2)]).unwrap();
    let whole = b.of.lock().unwrap().values().next().unwrap().clone();
    let (cut, later) = (format!("{AT}/{}/cut", hex::encode(MODEL.id)), format!("{AT}/{}/later", hex::encode(MODEL.id)));
    // cut anywhere, or with any byte changed: an error or other rows, never a crash
    for n in 0..whole.len() {
        let _ = read(&MODEL, &whole[..n]);
        let mut x = whole.clone();
        x[n] ^= 0xff;
        let _ = read(&MODEL, &x);
    }
    let mut huge = whole[..head(&MODEL).len() + 40].to_vec();
    huge.extend(u32::MAX.to_le_bytes());
    assert!(matches!(read(&MODEL, &huge), Err(Bad::Damaged)));
    b.put(&cut, &whole[..whole.len() - 3]).unwrap();
    let mut x = whole.clone();
    x[3] = VERSION + 1;
    b.put(&later, &x).unwrap();
    i.renew(&b).unwrap();
    assert_eq!(i.len(), 2);
    i.tidy(&b).unwrap();
    let there = b.of.lock().unwrap();
    assert!(!there.contains_key(&cut) && there.contains_key(&later));
}

#[test]
fn what_a_later_version_says_of_a_picture_outlives_a_sweep() {
    let b = Mem::default();
    let mut bytes = head(&MODEL);
    for n in [1, 2] {
        let mut one = Vec::new();
        written(&any(n), &mut one);
        // a part of a kind that is not known here
        one.extend([9, 3, 0, 0, 0]);
        one.extend(*b"new");
        let long = (one.len() - 44) as u32;
        one[40..44].copy_from_slice(&long.to_le_bytes());
        bytes.extend(one);
    }
    b.put(&format!("{AT}/{}/new", hex::encode(MODEL.id)), &bytes).unwrap();
    let mut i = Index::new(AT, MODEL);
    i.renew(&b).unwrap();
    assert_eq!(i.len(), 2);
    i.sweep(&b, &|i, _| *i != id(1)).unwrap();
    let there = b.of.lock().unwrap();
    assert!(there.values().next().unwrap().ends_with(b"new") && there.len() == 1);
}

#[test]
fn many_small_files_become_few_and_lose_nothing() {
    let b = Mem::default();
    let mut i = Index::new(AT, MODEL);
    for n in 0..40 {
        i.write(&b, &[any(n)]).unwrap();
    }
    i.tidy(&b).unwrap();
    assert!(b.of.lock().unwrap().len() < LOOSE);
    let mut other = Index::new(AT, MODEL);
    other.renew(&b).unwrap();
    assert!((0..40).all(|n| i.has(&id(n), 0) && other.has(&id(n), 0)));
    assert_eq!(found(&i, [1.0, 0.0, 0.0, 0.0]), found(&other, [1.0, 0.0, 0.0, 0.0]));
}

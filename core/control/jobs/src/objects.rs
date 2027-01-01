//! A private job's objects in the owner's space on the owner's boxes
//! (docs/design/ci.md, Carrying a private job): the sealed deliveries, the
//! sealed source and the sealed results, each in parts of 16 MB named
//! `ci/objects/<sha256 of the whole>/<parts>.<i>.<blake3 of the part>`, one
//! directory an object (stores list by directory). Every
//! byte is ciphertext; a part is checked against its name and the whole
//! against its SHA-256 on the way out.
use crate::digest;
use commonty_control_worker::jobs::ObjectRef;
use commonty_storage::boxes::PieceStore;

pub const BASE: &str = "ci/objects/";
pub const PART: usize = 16 << 20;
/// An object read whole into memory, at most
pub const MOST: u64 = 4 << 30;

fn name(oid: &str, total: usize, i: usize, part: &[u8]) -> String {
    format!("{BASE}{oid}/{total}.{i}.{}", blake3::hash(part).to_hex())
}

/// The bytes onto every store given; refused only if none took them
pub fn put(stores: &[&dyn PieceStore], bytes: &[u8]) -> Result<ObjectRef, String> {
    let oid = digest(bytes);
    let parts: Vec<&[u8]> = if bytes.is_empty() { vec![&[][..]] } else { bytes.chunks(PART).collect() };
    let mut took = 0;
    for s in stores {
        if parts.iter().enumerate().all(|(i, p)| s.put(&name(&oid, parts.len(), i, p), p).is_ok()) {
            took += 1;
        }
    }
    if took == 0 {
        return Err("no box took the job's object".into());
    }
    Ok(ObjectRef { oid, size: bytes.len() as u64 })
}

/// The object back from one store, whole and checked; a part whose bytes do
/// not match its name, or a whole that does not match its SHA-256, is refused
pub fn get(store: &dyn PieceStore, object: &ObjectRef) -> Result<Vec<u8>, String> {
    if !object.valid() || object.size > MOST {
        return Err("object bounds".into());
    }
    let total = (object.size as usize).div_ceil(PART).max(1);
    let listed = store.list(&format!("{BASE}{}/", object.oid)).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(object.size as usize);
    for i in 0..total {
        let prefix = format!("{BASE}{}/{total}.{i}.", object.oid);
        let mut found = None;
        for n in listed.iter().filter(|n| n.starts_with(&prefix)) {
            let Ok(bytes) = store.get(n) else { continue };
            if n[prefix.len()..] == *blake3::hash(&bytes).to_hex() {
                found = Some(bytes);
                break;
            }
        }
        out.extend(found.ok_or_else(|| format!("part {i} of the object is not here whole"))?);
    }
    if out.len() as u64 != object.size || digest(&out) != object.oid {
        return Err("the object's bytes are not what was named".into());
    }
    Ok(out)
}

/// Whether a store that answers has no part of the object
pub fn gone(store: &dyn PieceStore, object: &ObjectRef) -> Result<bool, String> {
    parts(store, object).map(|p| p.is_empty())
}

/// Takes the object off a store, every part of it
pub fn remove(store: &dyn PieceStore, object: &ObjectRef) -> Result<(), String> {
    for part in parts(store, object)? {
        store.delete(&part).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn parts(store: &dyn PieceStore, object: &ObjectRef) -> Result<Vec<String>, String> {
    if !object.valid() {
        return Err("object bounds".into());
    }
    store.list(&format!("{BASE}{}/", object.oid)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::MemStore;

    #[test]
    fn objects_come_back_from_a_directory_store() {
        let dir = std::env::temp_dir().join(format!("ci-objects-{}", std::process::id()));
        let d = commonty_storage::boxes::DirStore::create(&dir).unwrap();
        let bytes = b"sealed".repeat(1000);
        let r = put(&[&d], &bytes).unwrap();
        assert_eq!(get(&d, &r).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_object_goes_whole_and_alone() {
        let dir = std::env::temp_dir().join(format!("ci-objects-gone-{}", std::process::id()));
        let on_disk = commonty_storage::boxes::DirStore::create(&dir).unwrap();
        let in_memory = MemStore::new(1 << 30);
        for s in [&on_disk as &dyn PieceStore, &in_memory] {
            let big = put(&[s], &vec![7u8; PART + 1]).unwrap();
            let other = put(&[s], b"another job's").unwrap();
            assert!(!gone(s, &big).unwrap());
            remove(s, &big).unwrap();
            assert!(gone(s, &big).unwrap() && get(s, &big).is_err());
            assert_eq!(get(s, &other).unwrap(), b"another job's");
            // gone already is no fault, and a made-up name reaches nothing
            remove(s, &big).unwrap();
            assert!(remove(s, &ObjectRef { oid: "..".into(), size: 1 }).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
        // a store that does not answer has not said it is gone
        in_memory.offline.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(gone(&in_memory, &ObjectRef { oid: "ab".repeat(32), size: 1 }).is_err());
    }

    #[test]
    fn objects_come_back_whole_and_checked() {
        let a = MemStore::new(1 << 30);
        let b = MemStore::new(1 << 30);
        let big: Vec<u8> = (0..(PART + 1000)).map(|i| (i * 7) as u8).collect();
        let r = put(&[&a, &b], &big).unwrap();
        assert_eq!(get(&a, &r).unwrap(), big);
        let empty = put(&[&a], b"").unwrap();
        assert_eq!(get(&a, &empty).unwrap(), b"");
        // a part another box made up beside the real one is passed over
        a.put(&format!("{BASE}{}/2.1.{}", r.oid, blake3::hash(b"junk").to_hex()), b"junk").unwrap();
        assert_eq!(get(&a, &r).unwrap(), big);
        // a store missing a part, or a wrong size, gives nothing
        let c = MemStore::new(1 << 30);
        assert!(get(&c, &r).is_err());
        assert!(get(&a, &ObjectRef { size: r.size - 1, ..r.clone() }).is_err());
    }
}

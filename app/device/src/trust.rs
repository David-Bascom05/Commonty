//! What this device has seen and must not be shown an older answer than:
//! which record is each organisation's, how far each record went, the
//! members' newest mail keys. Kept twice (`kept::read_twice`). Damaged in
//! both, the action that needs it is refused, never taken for a first look;
//! signing in again on this device begins it anew (`begin_again`). The rule
//! these follow: docs/design/core-data.md, Marks.
use commonty_storage::kept;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::io;
use std::path::Path;

pub const ORGS: &str = "access-orgs.json";
pub const ACCESS_SEEN: &str = "access-seen.json";
pub const MAIL_KEYS: &str = "mail-keys-seen.json";
/// The keys themselves, each beside the count and generation it stands with in
/// MAIL_KEYS. A file of its own: an earlier version takes a row of MAIL_KEYS
/// with more in it for damage, and does not look at this one
pub const MAIL_KEYS_WHOLE: &str = "mail-keys-whole.json";

/// The rows kept as `name`, each read by `row`; none only when nothing ever
/// was kept. One row that does not read makes the whole a damaged one: it
/// would else be missing without a word
pub fn read<R: DeserializeOwned, T>(dir: &Path, name: &str, row: impl Fn(R) -> Option<T>) -> Result<Vec<T>, String> {
    let rows = |b: &[u8]| serde_json::from_slice::<Vec<R>>(b).ok()?.into_iter().map(&row).collect::<Option<Vec<T>>>();
    match kept::read_twice(&dir.join(name), rows) {
        Ok(v) => Ok(v.unwrap_or_default()),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            eprintln!("{e}");
            Err("What this device remembers of other people's keys and records is damaged. Sign in again on this device to go on.".into())
        }
        Err(e) => Err(format!("{name} cannot be read now: {e}")),
    }
}

/// `rows` kept as `name`, when they are not what is there already
pub fn write<R: Serialize + DeserializeOwned + PartialEq>(dir: &Path, name: &str, rows: &[R]) -> Result<(), String> {
    if read(dir, name, |r: R| Some(r))? == rows {
        return Ok(());
    }
    let bytes = serde_json::to_vec(rows).map_err(|e| e.to_string())?;
    kept::write_twice(&dir.join(name), &bytes).map_err(|e| format!("{name} was not kept: {e}"))
}

/// The person has just signed in again here: what is damaged begins anew,
/// what is whole stays
pub(crate) fn begin_again(dir: &Path) -> io::Result<()> {
    // as whoever reads each: a row of any begins with a key
    let keyed = |b: &[u8]| {
        let rows = serde_json::from_slice::<Vec<Vec<serde_json::Value>>>(b).ok()?;
        rows.iter().all(|r| r.first().and_then(|k| k.as_str()).is_some_and(|k| k.len() == 64 && hex::decode(k).is_ok())).then_some(())
    };
    for name in [ORGS, ACCESS_SEEN, MAIL_KEYS, MAIL_KEYS_WHOLE] {
        kept::give_up_damaged(&dir.join(name), keyed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Row = (String, u64);

    fn hex_row((k, n): Row) -> Option<([u8; 32], u64)> {
        Some((hex::decode(k).ok()?.try_into().ok()?, n))
    }

    #[test]
    fn a_damaged_memory_is_refused_until_the_person_signs_in_again() {
        let dir = tempfile::TempDir::new().unwrap();
        let (dir, seen) = (dir.path(), vec![("0a".repeat(32), 7), ("0c".repeat(32), 8)]);
        assert_eq!(read(dir, ACCESS_SEEN, hex_row).unwrap(), vec![]);
        write(dir, ACCESS_SEEN, &seen).unwrap();
        write(dir, ORGS, &seen).unwrap();
        let whole = read(dir, ACCESS_SEEN, hex_row).unwrap();
        let files = kept::twins(&dir.join(ACCESS_SEEN));
        let held = std::fs::read(&files[0]).unwrap();
        for bad in kept::every_damage(&held) {
            // one copy damaged: the other stands; both: an error
            for (one, two) in [(&bad, &held), (&held, &bad), (&bad, &bad)] {
                std::fs::write(&files[0], one).unwrap();
                std::fs::write(&files[1], two).unwrap();
                match read(dir, ACCESS_SEEN, hex_row) {
                    Ok(v) => assert_eq!(v, whole),
                    Err(e) => assert!(one == two && e.contains("Sign in again")),
                }
            }
        }
        assert!(write(dir, ACCESS_SEEN, &seen).is_err(), "nothing is written over it");
        begin_again(dir).unwrap();
        assert_eq!(read(dir, ACCESS_SEEN, hex_row).unwrap(), vec![]);
        assert_eq!(read(dir, ORGS, hex_row).unwrap(), whole, "what is whole stays");
    }

    // an earlier version's file has no hash: no cut of it, and no row that
    // does not read, gives fewer rows
    #[test]
    fn an_earlier_versions_rows_are_all_read_or_none() {
        let old = serde_json::to_vec(&[("0a".repeat(32), 7), ("0c".repeat(32), 8)]).unwrap();
        for bad in kept::every_damage(&old) {
            let dir = tempfile::TempDir::new().unwrap();
            std::fs::write(dir.path().join(ORGS), &bad).unwrap();
            if let Ok(rows) = read(dir.path(), ORGS, hex_row) {
                assert_eq!(rows.len(), 2, "{}", String::from_utf8_lossy(&bad));
            }
        }
    }
}

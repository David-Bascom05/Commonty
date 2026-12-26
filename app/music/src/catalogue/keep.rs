//! What the catalogues answered, kept on this device so Home and a search
//! made before draw at once. Each answer is sealed under a key of this device
//! and its file is named by a keyed hash: neither what was searched for nor
//! what was played is readable on the disk. Bounded in number; the oldest go.
use commonty_storage::crypto;
use serde::{de::DeserializeOwned, Serialize};
use std::path::PathBuf;

/// The kinds of thing kept, each a folder of its own, and the most of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What { Rows, Searches, Pages, Covers, Mine }
impl What {
    fn folder(self) -> &'static str { match self { What::Rows => "rows", What::Searches => "searches", What::Pages => "pages", What::Covers => "covers", What::Mine => "mine" } }
    fn most(self) -> usize { match self { What::Rows => 100, What::Searches => 300, What::Pages => 300, What::Covers => 3000, What::Mine => 100 } }
}

pub(crate) struct Keep { dir: PathBuf, key: zeroize::Zeroizing<[u8; 32]> }

impl Keep {
    pub fn new(dir: PathBuf, key: [u8; 32]) -> Keep { Keep { dir, key: zeroize::Zeroizing::new(key) } }

    fn file(&self, name: &str) -> String { hex::encode(&blake3::keyed_hash(&self.key, name.as_bytes()).as_bytes()[..20]) }

    /// The bytes and when they were kept. None: nothing there. An error: there is something that cannot be read.
    pub fn bytes(&self, what: What, name: &str) -> Result<Option<(u64, Vec<u8>)>, String> { self.read(what, &self.file(name)) }

    fn read(&self, what: What, file: &str) -> Result<Option<(u64, Vec<u8>)>, String> {
        let sealed = match std::fs::read(self.dir.join(what.folder()).join(file)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        // sealed to its own name: one answer put in another's place does not open
        let plain = crypto::open(&self.key, format!("{}/{file}", what.folder()).as_bytes(), &sealed).map_err(|e| e.to_string())?;
        let at = plain.get(..8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes).ok_or("a kept answer too short")?;
        Ok(Some((at, plain[8..].to_vec())))
    }

    pub fn put_bytes(&self, what: What, name: &str, at: u64, bytes: &[u8]) -> Result<(), String> {
        let file = format!("{}/{}", what.folder(), self.file(name));
        let mut plain = at.to_le_bytes().to_vec();
        plain.extend_from_slice(bytes);
        let sealed = crypto::seal(&self.key, file.as_bytes(), &plain).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&self.dir, &file, &sealed, None).map_err(|e| e.to_string())
    }

    /// A kept answer that cannot be read is no answer: it is asked for again.
    pub fn get<T: DeserializeOwned>(&self, what: What, name: &str) -> Option<(u64, T)> {
        let (at, b) = self.bytes(what, name).ok().flatten()?;
        Some((at, serde_json::from_slice(&b).ok()?))
    }

    pub fn put<T: Serialize>(&self, what: What, name: &str, at: u64, v: &T) -> Result<(), String> {
        self.put_bytes(what, name, at, &serde_json::to_vec(v).map_err(|e| e.to_string())?)
    }

    /// Every kept answer of a kind that reads; an error when it cannot be told what is there.
    pub fn all<T: DeserializeOwned>(&self, what: What) -> Result<Vec<T>, String> {
        Ok(self.files(what)?.into_iter().filter_map(|(_, f)| self.read(what, &f).ok().flatten()).filter_map(|(_, b)| serde_json::from_slice(&b).ok()).collect())
    }

    // by age, the oldest first
    fn files(&self, what: What) -> Result<Vec<(std::time::SystemTime, String)>, String> {
        let dir = match std::fs::read_dir(self.dir.join(what.folder())) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        let mut all: Vec<_> = dir.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.file_name().into_string().ok()?))).collect();
        all.sort();
        Ok(all)
    }

    /// The oldest let go, down to the most kept; none when they cannot be listed.
    pub fn prune(&self, what: What) {
        let Ok(all) = self.files(what) else { return };
        for (_, f) in all.iter().take(all.len().saturating_sub(what.most())) { let _ = std::fs::remove_file(self.dir.join(what.folder()).join(f)); }
    }

    pub fn remove(&self, what: What, name: &str) -> Result<(), String> { gone(std::fs::remove_file(self.dir.join(what.folder()).join(self.file(name)))) }

    pub fn clear(&self, what: What) -> Result<(), String> { gone(std::fs::remove_dir_all(self.dir.join(what.folder()))) }
}

fn gone(r: std::io::Result<()>) -> Result<(), String> {
    match r { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()), _ => Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_reads_back_and_neither_the_words_nor_the_answer_is_on_the_disk() {
        let t = tempfile::tempdir().unwrap();
        let k = Keep::new(t.path().into(), [7; 32]);
        k.put(What::Searches, "archive beethoven", 50, &vec!["Moonlight".to_string()]).unwrap();
        assert_eq!(k.get::<Vec<String>>(What::Searches, "archive beethoven"), Some((50, vec!["Moonlight".into()])));
        assert_eq!(k.get::<Vec<String>>(What::Searches, "archive bach"), None);
        let (_, file) = k.files(What::Searches).unwrap().remove(0);
        let raw = std::fs::read(t.path().join("searches").join(&file)).unwrap();
        for w in ["eethoven", "oonlight"] {
            assert!(!file.contains(w) && !raw.windows(w.len()).any(|x| x == w.as_bytes()));
        }
        // another device's key, or one answer put in another's place: nothing opens
        assert_eq!(Keep::new(t.path().into(), [8; 32]).get::<Vec<String>>(What::Searches, "archive beethoven"), None);
        std::fs::copy(t.path().join("searches").join(&file), t.path().join("searches").join(k.file("archive bach"))).unwrap();
        assert_eq!(k.get::<Vec<String>>(What::Searches, "archive bach"), None);
        assert!(k.bytes(What::Searches, "archive bach").is_err(), "there, and not readable: told apart from nothing there");
        k.clear(What::Searches).unwrap();
        k.clear(What::Searches).unwrap();
        assert!(k.all::<Vec<String>>(What::Searches).unwrap().is_empty());
        // something in the folder's place: not told as nothing kept
        std::fs::write(t.path().join("pages"), b"x").unwrap();
        assert!(k.all::<Vec<String>>(What::Pages).is_err());
    }

    #[test]
    fn the_oldest_answers_go_when_there_are_too_many() {
        let t = tempfile::tempdir().unwrap();
        let k = Keep::new(t.path().into(), [7; 32]);
        for i in 0..What::Rows.most() + 5 { k.put(What::Rows, &format!("r{i}"), i as u64, &i).unwrap(); }
        k.prune(What::Rows);
        assert_eq!(k.files(What::Rows).unwrap().len(), What::Rows.most());
        assert!(k.get::<usize>(What::Rows, "r104").is_some());
    }
}

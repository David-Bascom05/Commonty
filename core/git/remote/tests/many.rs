// A member with many repositories: what reading them looks at grows with the
// repositories, not with each of them times every file of the member's
use commonty_git::app::{Action, Local};
use commonty_git::order::{self, Head, Order};
use commonty_git::storage::Storage;
use commonty_storage::boxes::PieceStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{Client, Listed};
use commonty_storage::keys::{DeviceKey, Key, Signers};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Ordered(Mutex<BTreeMap<[u8; 32], Head>>);

impl Order for Ordered {
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<Head>, bool), String> {
        Ok((self.0.lock().unwrap().get(repo).copied(), true))
    }
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<Head, String> {
        let mut heads = self.0.lock().unwrap();
        let next = order::rule::next(heads.get(repo), seq, meta, public, &[0; 32]).map_err(|r| format!("{r:?}"))?;
        heads.insert(*repo, next);
        Ok(next)
    }
    fn migrated(&self) -> Result<(), String> {
        Ok(())
    }
}

// the member's storage, which counts the files its listings gave
struct Counting(Client, Cell<usize>);

impl Counting {
    fn count(&self, l: Vec<Listed>) -> Vec<Listed> {
        self.1.set(self.1.get() + l.len());
        l
    }
}

impl Storage for Counting {
    fn owner(&self) -> Key { self.0.owner() }
    fn signers(&self) -> Signers { self.0.signers() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.0.device_key() }
    fn dir(&self) -> &Path { self.0.dir() }
    fn boxes(&self) -> &[BoxRec] { Storage::boxes(&self.0) }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { self.0.store(place) }
    fn list(&self) -> Vec<Listed> { self.count(self.0.list()) }
    fn list_under(&self, folder: &str) -> Vec<Listed> { self.count(self.0.list_under(folder)) }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { Storage::get(&self.0, name) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { Storage::put(&mut self.0, name, data) }
    fn delete(&mut self, name: &str) -> Result<(), String> { Storage::delete(&mut self.0, name) }
    fn sync(&mut self) -> Result<(), String> { Storage::sync(&mut self.0) }
    fn put_reader(&mut self, name: &str, r: &mut dyn Read) -> Result<(), String> { Storage::put_reader(&mut self.0, name, r) }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { Storage::reader(&self.0, name) }
}

#[test]
fn reading_the_repositories_looks_at_each_ones_own_files() {
    let tmp = tempfile::tempdir().unwrap();
    // files looked at, for `repos` repositories among `others` other files
    let looked_at = |name: &str, repos: usize, others: usize| {
        let dir = tmp.path().join(name);
        let (mut c, _) = Client::init(&dir.join("storage"), "laptop").unwrap();
        std::fs::create_dir_all(dir.join("box")).unwrap();
        c.add_box(&dir.join("box"), "r", "h", "box").unwrap();
        c.sync().unwrap();
        order::set(&c.owner(), Some(Arc::new(Ordered::default())));
        for i in 0..others {
            c.put(&format!("Work/{i}.txt"), b"x").unwrap();
        }
        let local = Local::new(&dir.join("git"), "sam");
        let mut c = Counting(c, Cell::new(0));
        for i in 0..repos {
            local.run(&mut c, Action::Create { repo: format!("repo{i:03}"), description: String::new(), public: false }).unwrap();
        }
        c.1.set(0);
        let cards = local.run(&mut c, Action::Refresh { repo: None }).unwrap();
        assert_eq!(cards.as_array().map(|a| a.len()), Some(repos), "{cards}");
        c.1.get()
    };
    let few = looked_at("few", 5, 0);
    assert_eq!(looked_at("among others", 5, 300), few, "the member's other files are not looked at");
    let many = looked_at("many", 40, 0);
    assert!(many <= few * 8, "8 times the repositories: {few} files looked at, then {many}");
}

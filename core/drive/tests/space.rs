use commonty_drive::space::{SharedFiles, SpaceStore, Spaces};
use commonty_drive::store::{DriveStore, Spot, StageId, StoreError};
use commonty_drive::VersionId;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

// a service that refuses every save, and counts what it was made to hold
#[derive(Default)]
struct Refusing {
    named: RefCell<BTreeSet<String>>,
}

impl Spaces for Refusing {
    fn open(&self, _: &str, thing: &str, _: bool, _: &mut dyn FnMut(&mut dyn SharedFiles) -> Result<(), String>) -> Result<(), String> {
        self.named.borrow_mut().insert(thing.into());
        Err("recovery commitment is pending verified data placement".into())
    }
    fn new_thing(&self, record: &str, top: &str) -> Result<String, String> {
        Ok(format!("{record}/{top}"))
    }
    fn own_get(&self, path: &str, _: Option<VersionId>) -> Result<Vec<u8>, StoreError> {
        Err(StoreError::Missing(path.into()))
    }
    fn own_put(&self, _: &str, _: &[u8], _: Option<VersionId>) -> Result<VersionId, String> {
        Err("no own files".into())
    }
    fn own_delete(&self, _: &str, _: Option<VersionId>) -> Result<bool, String> {
        Ok(false)
    }
    fn now(&self) -> u64 {
        1
    }
}

#[test]
fn threat_a_thousand_refused_saves_leave_the_service_holding_one_name() {
    let spaces = Refusing::default();
    let things = BTreeMap::new();
    let staged = |_| Ok(Box::new(std::io::empty()) as Box<dyn std::io::Read>);
    let mut store = SpaceStore { spaces: &spaces, listing: &[], things: &things, staged: &staged, sending: &|_| Ok(()) };
    for _ in 0..1000 {
        // two files of one new folder
        for name in ["family/a.jpg", "family/b.jpg"] {
            let r = store.put_on(&Spot::space(&"ab".repeat(32), name), StageId(1), None);
            assert!(matches!(r, Err(StoreError::Later(_))), "{r:?}");
        }
    }
    assert_eq!(spaces.named.borrow().len(), 1);
}

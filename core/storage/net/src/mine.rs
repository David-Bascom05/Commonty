//! "This box is mine" at the storage Worker (docs/design/accounts.md,
//! Privacy; storage's mine.rs): the slots the member's records are kept in.
//! Every request about a record is signed by that record's slot key, never
//! by a device: the Worker cannot tell whose a record is, nor which records
//! are one owner's.
use crate::arbiter::Worker;
use commonty_storage::keys::{Key, KeySigner};
use commonty_storage::mine::Slots;
use ed25519_dalek::SigningKey;
use std::sync::Arc;

pub use commonty_storage::mine::{
    add_box, contributed, leaving, list_boxes, my_boxes, remove_box, rename_box, settle, MyBox,
};

/// The storage Worker at `base`, as the place records are kept
pub struct WorkerSlots {
    base: String,
    // lists with it; nothing is signed for a list
    asker: Arc<dyn KeySigner>,
}

impl WorkerSlots {
    pub fn new(base: &str, asker: Arc<dyn KeySigner>) -> WorkerSlots {
        WorkerSlots {
            base: base.to_string(),
            asker,
        }
    }
}

impl Slots for WorkerSlots {
    fn list(&self) -> Result<Vec<(Key, Vec<u8>)>, String> {
        Worker::new(&self.base, self.asker.clone()).mine_list()
    }

    fn put(
        &self,
        by: SigningKey,
        id: &Key,
        slot: &Key,
        sealed: Option<&[u8]>,
    ) -> Result<(), String> {
        Worker::new(&self.base, Arc::new(by)).mine_put(id, slot, sealed)
    }
}

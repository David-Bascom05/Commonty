//! The only way from S3 to the store: every operation takes the key check's
//! `Permit`, and works on exactly the bucket and name it permits.

use crate::store::{Expect, Failed, Listed, Object, Store};
use commonty_accounts_limited::check::Permit;
use commonty_accounts_limited::services::Bucket;

pub fn get(store: &dyn Store, permit: &Permit<Bucket>) -> Result<Option<Object>, Failed> {
    store.get(permit.thing(), permit.part())
}

/// A permit for another action writes nothing, and says the condition failed.
pub fn put(store: &dyn Store, permit: &Permit<Bucket>, object: Object, expect: &Expect) -> Result<bool, Failed> {
    if !matches!(permit.action(), Bucket::Add | Bucket::Overwrite) {
        return Ok(false);
    }
    store.put(permit.thing(), permit.part(), object, expect)
}

pub fn delete(store: &dyn Store, permit: &Permit<Bucket>) -> Result<(), Failed> {
    if permit.action() != Bucket::Delete {
        return Ok(());
    }
    store.delete(permit.thing(), permit.part())
}

/// Names under what the permit names.
pub fn list(store: &dyn Store, permit: &Permit<Bucket>, after: &str, most: usize) -> Result<Vec<(String, Listed)>, Failed> {
    store.list(permit.thing(), permit.part(), after, most)
}

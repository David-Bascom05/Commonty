//! The only way from S3 to the store: every operation takes the key check's
//! `Permit`, and works on exactly the bucket and name it permits.

use crate::store::{Expect, Object, Store};
use commonty_accounts_limited::check::Permit;
use commonty_accounts_limited::services::Bucket;

pub fn get(store: &dyn Store, permit: &Permit<Bucket>) -> Option<Object> {
    store.get(permit.thing(), permit.part())
}

pub fn put(store: &dyn Store, permit: &Permit<Bucket>, object: Object, expect: &Expect) -> bool {
    matches!(permit.action(), Bucket::Add | Bucket::Overwrite)
        && store.put(permit.thing(), permit.part(), object, expect)
}

pub fn delete(store: &dyn Store, permit: &Permit<Bucket>) {
    if permit.action() == Bucket::Delete {
        store.delete(permit.thing(), permit.part())
    }
}

/// Names under what the permit names.
pub fn list(store: &dyn Store, permit: &Permit<Bucket>, after: &str, most: usize) -> Vec<(String, Object)> {
    store.list(permit.thing(), permit.part(), after, most)
}

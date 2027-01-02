//! A library's entries, in parts by their ids: a copy of it shares every part
//! with the library it was made from, and a change copies the one part it is
//! in. A library of 100,000 is copied for each change (the store's shared.rs).
use crate::library::Item;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::sync::Arc;

const PARTS: usize = 256;
type Id = [u8; 32];
type Part = BTreeMap<Id, Arc<Item>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Items(Vec<Arc<Part>>);

impl Default for Items {
    fn default() -> Self { Items(vec![Arc::default(); PARTS]) }
}

// a byte that is random in every id: their first ones are when it was made
fn part(id: &Id) -> usize { usize::from(id[15]) }
fn id_of(hex: &str) -> Option<Id> { crate::fingerprint::parse(hex) }

impl Items {
    pub fn of(&self, id: &Id) -> Option<&Item> { self.0[part(id)].get(id).map(|i| &**i) }
    /// By the id as the window names it
    pub fn get(&self, hex: &str) -> Option<&Item> { self.of(&id_of(hex)?) }
    pub fn contains_key(&self, hex: &str) -> bool { self.get(hex).is_some() }
    pub fn get_mut(&mut self, id: &Id) -> Option<&mut Item> {
        // one that is not there copies nothing
        self.of(id)?;
        Arc::make_mut(&mut self.0[part(id)]).get_mut(id).map(Arc::make_mut)
    }
    /// The entry that had this id, if one did
    pub fn insert(&mut self, item: Item) -> Option<Arc<Item>> { Arc::make_mut(&mut self.0[part(&item.id)]).insert(item.id, Arc::new(item)) }
    pub fn remove(&mut self, id: &Id) -> Option<Item> {
        self.of(id)?;
        Arc::make_mut(&mut self.0[part(id)]).remove(id).map(Arc::unwrap_or_clone)
    }
    pub fn values(&self) -> impl Iterator<Item = &Item> { self.0.iter().flat_map(|p| p.values()).map(|i| &**i) }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Item> { self.0.iter_mut().flat_map(|p| Arc::make_mut(p).values_mut()).map(Arc::make_mut) }
    pub fn len(&self) -> usize { self.0.iter().map(|p| p.len()).sum() }
    pub fn is_empty(&self) -> bool { self.0.iter().all(|p| p.is_empty()) }
}

fn trees(parts: Vec<Vec<(Id, Arc<Item>)>>) -> Vec<Arc<Part>> { parts.into_iter().map(|p| Arc::new(p.into_iter().collect())).collect() }

impl FromIterator<Arc<Item>> for Items {
    fn from_iter<T: IntoIterator<Item = Arc<Item>>>(items: T) -> Self {
        let mut parts: Vec<Vec<(Id, Arc<Item>)>> = vec![Vec::new(); PARTS];
        for i in items { parts[part(&i.id)].push((i.id, i)); }
        Items(std::thread::scope(|s| {
            // on every core, once that is less than a thread costs
            let each = if parts[0].len() < 32 { PARTS } else { PARTS / 8 };
            let mut made = Vec::with_capacity(PARTS);
            let mut left = parts.into_iter();
            let (mut rest, here): (Vec<_>, Vec<_>) = (Vec::new(), left.by_ref().take(each).collect());
            loop {
                let some: Vec<_> = left.by_ref().take(each).collect();
                if some.is_empty() { break; }
                rest.push(s.spawn(move || trees(some)));
            }
            made.extend(trees(here));
            for t in rest { made.extend(t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))); }
            made
        }))
    }
}

impl std::ops::Index<&str> for Items {
    type Output = Item;
    fn index(&self, hex: &str) -> &Item { self.get(hex).expect("no entry of that id") }
}

impl Serialize for Items {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.collect_map(self.values().map(|i| (hex::encode(i.id), i))) }
}
impl<'d> Deserialize<'d> for Items {
    fn deserialize<D: Deserializer<'d>>(d: D) -> Result<Self, D::Error> {
        Ok(BTreeMap::<String, Item>::deserialize(d)?.into_values().map(Arc::new).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::item;

    #[test]
    fn a_change_copies_one_part_and_leaves_the_copy_before_as_it_was() {
        let all: Items = (0..=255).map(|n| Arc::new(item(n, i64::from(n)))).collect();
        let mut next = all.clone();
        next.get_mut(&[7; 32]).unwrap().favourite = true;
        next.remove(&[9; 32]).unwrap();
        next.insert(item(10, 5));
        assert!(!all.of(&[7; 32]).unwrap().favourite && all.of(&[9; 32]).is_some());
        assert_eq!((all.len(), next.len()), (256, 255));
        let same = all.0.iter().zip(&next.0).filter(|(a, b)| Arc::ptr_eq(a, b)).count();
        assert_eq!(same, PARTS - 3);
        assert!(next.get_mut(&[9; 32]).is_none() && !next.contains_key(&"09".repeat(32)) && next["07".repeat(32).as_str()].favourite);
    }
}

//! Which packs of grid tiles there are, and which pictures each holds, as this
//! device last saw them: kept on its disk, for a tile is shown from the pack
//! it is in before storage is asked anything.
use commonty_photos_core::pack::Size;
use commonty_records::codec::{Reader, Writer};
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

type Id = [u8; 32];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pack {
    // its stamp when its table was read: it is read again only once it changed
    pub stamp: String,
    pub ids: Arc<Vec<Id>>,
}

// an id is random already: eight of its bytes are as good as a hash of it
#[derive(Default)]
struct Own(u64);
impl Hasher for Own {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, b: &[u8]) { if let Some(b) = b.get(8..16).and_then(|b| b.try_into().ok()) { self.0 = u64::from_le_bytes(b); } }
    fn write_usize(&mut self, _: usize) {}
}
type ById = HashMap<Id, Arc<str>, BuildHasherDefault<Own>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Packs {
    packs: BTreeMap<String, Pack>,
    // "<size>/<month>", and its packs in their order
    months: BTreeMap<String, Vec<String>>,
    // the pack each picture is in, by size
    at: [ById; 2],
}

// "photos/p/<size>/<month>-<n>", or a conflict copy of it
fn parts(name: &str) -> Option<(usize, &str, &str)> {
    let (size, file) = name.strip_prefix("photos/p/")?.split_once('/')?;
    let (month, n) = file.rsplit_once('-')?;
    Some((side(size)?, month, n))
}
fn side(size: &str) -> Option<usize> { [Size::Grid, Size::Grid2x].iter().position(|s| s.name() == size) }
fn of(name: &str) -> Option<String> { parts(name).map(|(s, month, _)| key([Size::Grid, Size::Grid2x][s], month)) }
fn key(size: Size, month: &str) -> String { format!("{}/{month}", size.name()) }
fn order(name: &str) -> u64 { parts(name).and_then(|(_, _, n)| n.parse().ok()).unwrap_or(0) }

impl Packs {
    pub fn of(mut all: Vec<(String, Pack)>) -> Packs {
        all.retain(|(n, _)| parts(n).is_some());
        all.sort_by_cached_key(|(n, _)| (of(n), order(n)));
        let mut out = Packs::default();
        for (name, _) in &all { if let Some(m) = of(name) { out.months.entry(m).or_default().push(name.clone()); } }
        let side_of = |s: usize| {
            let here = || all.iter().filter(move |(n, _)| parts(n).is_some_and(|p| p.0 == s));
            let mut at = ById::with_capacity_and_hasher(here().map(|p| p.1.ids.len()).sum(), BuildHasherDefault::default());
            for (name, p) in here() { let name: Arc<str> = name.as_str().into(); at.extend(p.ids.iter().map(|i| (*i, name.clone()))); }
            at
        };
        out.at = std::thread::scope(|s| { let one = s.spawn(|| side_of(0)); let two = side_of(1); [one.join().unwrap_or_else(|_| side_of(0)), two] });
        out.packs = all.into_iter().collect();
        out
    }

    pub fn stands(&self, listed: &[(String, String)]) -> bool { listed.len() == self.packs.len() && listed.iter().all(|(n, s)| self.packs.get(n).is_some_and(|p| p.stamp == *s)) }
    pub fn get(&self, name: &str) -> Option<&Pack> { self.packs.get(name) }
    pub fn at(&self, size: Size, id: &Id) -> Option<&str> { self.at.get(side(size.name())?)?.get(id).map(|n| &**n) }
    /// A month's packs, in their order
    pub fn named(&self, size: Size, month: u32) -> Vec<String> { self.months.get(&key(size, &month.to_string())).cloned().unwrap_or_default() }

    pub fn set(&mut self, name: &str, stamp: String, ids: Vec<Id>) {
        let Some((s, _, _)) = parts(name) else { return };
        self.drop(name);
        let at: Arc<str> = name.into();
        for i in &ids { self.at[s].insert(*i, at.clone()); }
        if let Some(m) = of(name) {
            let names = self.months.entry(m).or_default();
            names.insert(names.partition_point(|n| order(n) < order(name)), name.into());
        }
        self.packs.insert(name.into(), Pack { stamp, ids: Arc::new(ids) });
    }

    pub fn drop(&mut self, name: &str) {
        let (Some(p), Some((s, _, _))) = (self.packs.remove(name), parts(name)) else { return };
        for i in p.ids.iter() { if self.at[s].get(i).is_some_and(|n| **n == *name) { self.at[s].remove(i); } }
        let Some(month) = of(name) else { return };
        if let Some(names) = self.months.get_mut(&month) { names.retain(|n| n != name); }
        if self.months.get(&month).is_some_and(Vec::is_empty) { self.months.remove(&month); }
    }

    /// The conflict copies of a pack that has them in it now
    pub fn folded(&mut self, name: &str) {
        let copy = format!("{name} (conflict from ");
        for n in self.packs.range(copy.clone()..).take_while(|(n, _)| n.starts_with(&copy)).map(|(n, _)| n.clone()).collect::<Vec<_>>() { self.drop(&n); }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u8(1);
        for (name, p) in &self.packs {
            w.bytes(name.as_bytes());
            w.bytes(p.stamp.as_bytes());
            w.varint(p.ids.len() as u64);
            for i in p.ids.iter() { w.raw(i); }
        }
        w.0
    }

    /// None unless all of it reads: then storage is asked
    pub fn decode(b: &[u8]) -> Option<Packs> {
        let mut r = Reader(b);
        let mut all = Vec::new();
        if r.u8()? != 1 { return None; }
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        while !r.done() {
            let (name, stamp) = (text(r.bytes()?)?, text(r.bytes()?)?);
            let n = r.count(32)?;
            let ids = r.raw(n * 32)?.chunks_exact(32).filter_map(|c| c.try_into().ok()).collect();
            all.push((name, Pack { stamp, ids: Arc::new(ids) }));
        }
        Some(Packs::of(all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_what_was_known_however_it_came_to_be() {
        let id = |n: u8| [n; 32];
        let mut p = Packs::default();
        p.set("photos/p/g/202401-10", "b".into(), vec![id(3)]);
        p.set("photos/p/g/202401-2", "a".into(), vec![id(1), id(2)]);
        p.set("photos/p/g/202401-2 (conflict from phone)", "c".into(), vec![id(4)]);
        p.set("photos/p/g2/202401-2", "a".into(), vec![id(1)]);
        p.folded("photos/p/g/202401-2");
        p.set("photos/p/g/202401-2", "d".into(), vec![id(1), id(4)]);
        assert_eq!(p.named(Size::Grid, 202401), ["photos/p/g/202401-2", "photos/p/g/202401-10"]);
        assert_eq!((p.at(Size::Grid, &id(4)), p.at(Size::Grid, &id(2)), p.at(Size::Grid2x, &id(1))), (Some("photos/p/g/202401-2"), None, Some("photos/p/g2/202401-2")));
        assert_eq!(Packs::decode(&p.encode()).unwrap(), p);
        assert!(p.stands(&[("photos/p/g/202401-2".into(), "d".into()), ("photos/p/g/202401-10".into(), "b".into()), ("photos/p/g2/202401-2".into(), "a".into())]));
        let whole = p.encode();
        assert!(Packs::decode(&whole[..whole.len() - 5]).is_none());
        p.drop("photos/p/g/202401-10");
        assert!(p.at(Size::Grid, &id(3)).is_none() && p.named(Size::Grid, 202401).len() == 1);
    }
}

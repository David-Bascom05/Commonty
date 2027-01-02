//! An unlocked phone grants its add key (docs/design/add-key.md, "The parts"):
//! what a locked one may then put down, where, and until when.
use super::Client;
use crate::adder::{below_nine_tenths, Grant, ADDERS, GOOD_FOR, MOST_BYTES, MOST_PARTS};
use crate::boxes::PieceStore;
use crate::keys::{DeviceKey, Key};
use crate::sending::Upload;
use crate::Error;
use std::collections::BTreeSet;
use std::sync::Arc;

/// To so many boxes each part goes, in different homes where there are that many
const BOXES: usize = 3;

struct Place {
    place: u64,
    home: String,
    store: Arc<dyn PieceStore>,
}

/// The boxes as this device has them, to ask with no client held
pub struct Granting {
    places: Vec<Place>,
    owner: Key,
    device: Arc<dyn DeviceKey>,
    gen: u64,
    inbox: Key,
}

/// A grant, and what the phone needs beside it to send while locked
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Granted {
    pub grant: Grant,
    /// signed, as the boxes keep it
    pub signed: Vec<u8>,
    /// the account's inbox key of the grant's generation
    pub inbox: Key,
    /// the boxes to send to
    pub places: Vec<u64>,
}

impl Granting {
    /// The next grant of this device's add key. `last` is the highest number
    /// the phone remembers, 0 for none; it remembers this one's before it is
    /// put anywhere.
    pub fn next(&self, adder: &Key, last: u64, now: u64) -> Result<Granted, Error> {
        let (mut highest, mut free) = (last, vec![]);
        for p in &self.places {
            // a box that doesn't answer is not sent to
            let (Ok(names), Ok((left, _))) = (p.store.list(&format!("{ADDERS}/")), p.store.space()) else { continue };
            for n in names {
                let its = p.store.get(&n).ok().and_then(|b| Grant::open(&b).ok());
                if let Some(g) = its.filter(|g| g.owner == self.owner && g.device == self.device.public()) {
                    highest = highest.max(g.number);
                }
            }
            free.push((left, p));
        }
        free.sort_by_key(|(left, _)| std::cmp::Reverse(*left));
        // a home each at first, then whatever is left
        let mut homes = BTreeSet::new();
        let (mut chosen, rest): (Vec<_>, Vec<_>) = free.into_iter().partition(|(_, p)| homes.insert(&p.home));
        chosen.extend(rest);
        chosen.truncate(BOXES);
        let Some(half) = chosen.iter().map(|(left, _)| left / 2).min() else {
            return Err(Error::Refused("no box answers to grant an add key at".into()));
        };
        let number = highest.checked_add(1).ok_or(Error::Corrupt("add key grant"))?;
        let grant = Grant {
            owner: self.owner,
            device: self.device.public(),
            adder: *adder,
            gen: self.gen,
            number,
            ends: now.saturating_add(GOOD_FOR),
            bytes: half.min(MOST_BYTES),
            parts: MOST_PARTS,
            half,
        };
        let signed = grant.sign(self.device.as_ref())?;
        Ok(Granted { grant, signed, inbox: self.inbox, places: chosen.iter().map(|(_, p)| p.place).collect() })
    }

    /// Whether the rest of an upload fits at two of `places`, the boxes of the
    /// last grant, or at the one there is: all of it in `most`, as that grant
    /// has it, and the rest on the disk. A box that does not answer says
    /// nothing against it.
    pub fn fits(&self, u: &Upload, places: &[u64], most: u64) -> bool {
        let to: Vec<&Place> = self.places.iter().filter(|p| places.contains(&p.place)).collect();
        let full = |p: &Place| p.store.space().is_ok_and(|(free, total)| !below_nine_tenths(total.saturating_sub(free), total, u.lacks(p.place)));
        u.size() <= most && to.iter().filter(|p| !full(p)).count() >= to.len().min(2)
    }

    /// Put at every box of the account, so that a filing device knows the key
    /// wherever it looks; the places that took it
    pub fn put(&self, g: &Granted) -> Vec<u64> {
        let name = format!("{ADDERS}/{}", crate::stripe::hex(&g.grant.adder));
        self.places.iter().filter(|p| p.store.put(&name, &g.signed).is_ok()).map(|p| p.place).collect()
    }
}

impl Client {
    pub fn granting(&self) -> Granting {
        let (gen, keys) = self.ring.current();
        let places = self.cat.boxes.iter().filter_map(|b| {
            Some(Place { place: b.place, home: b.home.clone(), store: self.stores.get(&b.place)?.clone() })
        });
        Granting { places: places.collect(), owner: self.owner(), device: self.device_key(), gen, inbox: keys.inbox_public() }
    }
}

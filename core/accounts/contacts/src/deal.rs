//! What one box holds of an app's space, and how the contact's device makes the
//! key of what the boxes and the Worker gave, and reads on from there.
use crate::space::{self, Entry, Of, Order};
use crate::split::{self, Share};
use crate::{parts, Key};
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::shared::SharedFile;
use std::collections::BTreeMap;

/// The order, the signature on it, and the box's own share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deal {
    pub order: Order,
    pub signature: [u8; 64],
    /// the contact's part of the key, sealed to them
    pub sealed: Vec<u8>,
    pub door: Vec<u8>,
    pub share: Share,
}

impl Deal {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.str("commonty contact kept v1");
        w.bytes(&self.order.bytes());
        w.raw(&self.signature);
        w.bytes(&self.sealed);
        w.bytes(&self.door);
        w.u32(self.share.at as u32);
        w.raw(&self.share.secret);
        w.buf
    }

    /// Whole and as its order says; whether the order counts is asked apart.
    pub fn read(r: &mut Reader) -> Result<Deal, String> {
        let e = |e: commonty_storage::Error| e.to_string();
        if r.string().map_err(e)? != "commonty contact kept v1" {
            return Err("not a contact's space".into());
        }
        let order = Order::read(r.bytes().map_err(e)?)?;
        let signature: [u8; 64] = r.raw(64).map_err(e)?.try_into().map_err(|_| "a signature")?;
        let (sealed, door) = (r.bytes().map_err(e)?.to_vec(), r.bytes().map_err(e)?.to_vec());
        let at = u16::try_from(r.u32().map_err(e)?).map_err(|e| e.to_string())?;
        let share = Share { at, secret: r.hash().map_err(e)? };
        if space::hash(&sealed) != order.sealed || space::hash(&door) != order.door {
            return Err("not the door or the part the order names".into());
        }
        if at == 0 || at > order.boxes {
            return Err("a share of no box".into());
        }
        if !order.signed(&signature) {
            return Err("bad signature".into());
        }
        Ok(Deal { order, signature, sealed, door, share })
    }
}

/// What the contact has in hand once it opened.
pub struct Given<'a> {
    /// what the boxes gave, whatever each has by now
    pub boxes: &'a [Deal],
    /// the users Worker's part, and the number of its key
    pub worker: (u64, Key),
    pub seal: &'a crypto_box::SecretKey,
}

/// Where the root lies, by the newest order whose key the parts make.
/// `may`: whether a key is a device of the person's that may say so.
pub fn open(of: &Of, given: &Given, may: &dyn Fn(&Key) -> bool) -> Result<SharedFile, String> {
    let (number, part) = given.worker;
    // one key's shares: those that go by the same check
    let mut keys: BTreeMap<&[u8], Vec<&Deal>> = BTreeMap::new();
    for d in given.boxes {
        if d.order.of == *of && d.order.key == number && may(&d.order.by) {
            keys.entry(&d.order.check).or_default().push(d);
        }
    }
    let mut why = "the boxes and the users Worker have not the same key yet".to_string();
    for deals in keys.into_values() {
        let Some(newest) = deals.iter().max_by_key(|d| d.order.number) else { continue };
        let mut shares: BTreeMap<u16, Share> = BTreeMap::new();
        for d in &deals {
            shares.insert(d.share.at, d.share.clone());
        }
        let boxes = newest.order.boxes;
        if shares.len() < split::majority(boxes) as usize {
            why = format!("{} of {boxes} boxes gave their share", shares.len());
            continue;
        }
        let shares: Vec<Share> = shares.into_values().collect();
        match parts::open(given.seal, &newest.sealed, &part, boxes, &newest.order.check, &shares).and_then(|k| space::open_door(&k, of, newest.order.number, &newest.door)) {
            Ok(root) => return Ok(root),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// Everything in the space, read from the root on. `owner`: the person's
/// storage; a file of anybody else's is refused.
pub fn entries(owner: &Key, root: &SharedFile, read: &mut dyn FnMut(&SharedFile) -> Result<Vec<u8>, String>) -> Result<Vec<Entry>, String> {
    let mut own = |f: &SharedFile| if f.signers.owner == *owner { read(f) } else { Err("a file of somebody else's".into()) };
    let mut all = Vec::new();
    for p in space::read_root(&own(root)?)? {
        all.extend(space::read_page(&own(&p)?)?);
    }
    if all.iter().flat_map(|e| &e.files).any(|f| f.1.signers.owner != *owner) {
        return Err("a file of somebody else's".into());
    }
    Ok(all)
}

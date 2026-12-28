//! What a device that left the account had signed (docs/design/storage.md,
//! What a device that left had signed): a line says which of its records
//! count from then on, by their hashes. Signed by a device the account lists;
//! never changed, and what counts is every such line's hashes together.
use crate::keys::{verify, Key, KeySigner, Signers};
use crate::{Client, Error};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

pub type Hash = [u8; 32];

const MAGIC: &[u8; 4] = b"CLF1";
const CONTEXT: &[u8] = b"commonty left v1\0";
/// The most records of one line; more make more lines
pub const MOST: usize = 100_000;
const FOLDER: &str = ".commonty/left/";
// lines read of one account: far past any it makes
const MOST_LINES: usize = 10_000;

/// Of what `device` signed, these count
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub account: Key,
    pub device: Key,
    /// the number of the account's link that took the device off
    pub link: u64,
    /// each the BLAKE3 hash of a whole record as stored, ascending
    pub records: Vec<Hash>,
    pub signer: Key,
    pub sig: [u8; 64],
}

impl Line {
    pub fn sign(account: Key, device: Key, link: u64, records: &BTreeSet<Hash>, by: &dyn KeySigner) -> Result<Line, Error> {
        if records.is_empty() || records.len() > MOST {
            return Err(Error::Refused(format!("a line says 1 to {MOST} records")));
        }
        let mut line = Line { account, device, link, records: records.iter().copied().collect(), signer: by.public(), sig: [0; 64] };
        line.sig = by.sign(&line.message());
        Ok(line)
    }

    fn body(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(140 + 32 * self.records.len());
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&self.account);
        b.extend_from_slice(&self.device);
        b.extend_from_slice(&self.link.to_le_bytes());
        b.extend_from_slice(&(self.records.len() as u32).to_le_bytes());
        self.records.iter().for_each(|r| b.extend_from_slice(r));
        b.extend_from_slice(&self.signer);
        b
    }

    fn message(&self) -> Vec<u8> {
        let mut m = CONTEXT.to_vec();
        m.extend_from_slice(&self.body());
        m
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.body();
        b.extend_from_slice(&self.sig);
        b
    }

    /// One form for one line: anything else is none
    pub fn decode(bytes: &[u8]) -> Option<Line> {
        fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
            let (a, rest) = b.split_first_chunk::<N>()?;
            *b = rest;
            Some(*a)
        }
        let b = &mut &bytes[..];
        if &take::<4>(b)? != MAGIC {
            return None;
        }
        let (account, device) = (take(b)?, take(b)?);
        let link = u64::from_le_bytes(take(b)?);
        let n = u32::from_le_bytes(take(b)?) as usize;
        if n == 0 || n > MOST || b.len() != 32 * n + 96 {
            return None;
        }
        let mut records: Vec<Hash> = Vec::with_capacity(n);
        for _ in 0..n {
            let r = take(b)?;
            if records.last().is_some_and(|l| *l >= r) {
                return None;
            }
            records.push(r);
        }
        Some(Line { account, device, link, records, signer: take(b)?, sig: take(b)? })
    }

    fn signed(&self) -> bool {
        verify(&self.signer, &self.message(), &self.sig)
    }
}

/// What counts of the devices that left, by their keys
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stays(Arc<BTreeMap<Key, BTreeSet<Hash>>>);

impl Stays {
    /// Of lines whose signature held (`checked`), those a device listed now signed
    fn of<'a>(lines: impl Iterator<Item = &'a Line>, now: &Signers) -> Stays {
        let mut all: BTreeMap<Key, BTreeSet<Hash>> = BTreeMap::new();
        for l in lines.filter(|l| l.account == now.owner && now.accepts(&l.signer)) {
            all.entry(l.device).or_default().extend(&l.records);
        }
        Stays(Arc::new(all))
    }

    pub fn has(&self, device: &Key, record: &Hash) -> bool {
        self.0.get(device).is_some_and(|r| r.contains(record))
    }

    /// The devices of which something counts
    pub fn devices(&self) -> impl Iterator<Item = &Key> {
        self.0.keys()
    }
}

/// The line in these bytes, if it is this account's and its signature holds
fn checked(bytes: &[u8], account: &Key, path: &str) -> Option<Line> {
    let l = Line::decode(bytes)?;
    (l.account == *account && path == name(&l, bytes) && l.signed()).then_some(l)
}

fn name(l: &Line, bytes: &[u8]) -> String {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!("{FOLDER}{}/{}", hex(&l.device), hex(blake3::hash(bytes).as_bytes()))
}

/// The lines a client has read, and what they came to
#[derive(Default)]
pub(crate) struct Read(Mutex<Lines>);

#[derive(Default)]
struct Lines {
    // by path, which has the line's hash: read once. None: no line
    read: BTreeMap<String, Option<Line>>,
    came_to: Option<(Signers, Stays)>,
}

impl Client {
    /// Who signs for this account, and what counts of the devices that left:
    /// for an app's records, never for what may be written or asked now
    pub fn signers_and_left(&self) -> Signers {
        let mut now = self.signers();
        now.left = self.stays(&now);
        now
    }

    fn stays(&self, now: &Signers) -> Stays {
        let mut l = self.left.0.lock().unwrap_or_else(|e| e.into_inner());
        let paths: BTreeSet<String> = self.list_under(FOLDER).into_iter().filter(|f| !f.conflict && f.size <= (140 + 64 + 32 * MOST) as u64).map(|f| f.path).take(MOST_LINES).collect();
        let had = l.read.len();
        l.read.retain(|p, _| paths.contains(p));
        let mut changed = l.read.len() != had;
        for p in paths {
            if l.read.contains_key(&p) {
                continue;
            }
            // one not here yet is asked for again the next time
            let Ok(b) = self.get(&p) else { continue };
            let line = checked(&b, &now.owner, &p);
            l.read.insert(p, line);
            changed = true;
        }
        if !changed {
            if let Some((_, stays)) = l.came_to.as_ref().filter(|(s, _)| s == now) {
                return stays.clone();
            }
        }
        let stays = Stays::of(l.read.values().flatten(), now);
        l.came_to = Some((now.clone(), stays.clone()));
        stays
    }

    /// Writes down which records of a device that left count, and signs again
    /// what lines of its own said of others. Those a line by a listed device
    /// has already are not said twice. How many lines were made
    pub fn keep_left(&mut self, device: Key, records: &BTreeSet<Hash>) -> Result<usize, Error> {
        let now = self.signers();
        if now.accepts(&device) || !self.account().signers_ever().accepts(&device) {
            return Err(Error::Refused("that device has not left the account".into()));
        }
        let me = self.device_key();
        if !now.accepts(&me.public()) {
            return Err(Error::Refused("this device is not in the account".into()));
        }
        let stays = self.stays(&now);
        let mut say: BTreeMap<Key, BTreeSet<Hash>> = BTreeMap::from([(device, records.clone())]);
        {
            let l = self.left.0.lock().unwrap_or_else(|e| e.into_inner());
            for line in l.read.values().flatten().filter(|l| l.signer == device && !now.accepts(&l.device)) {
                say.entry(line.device).or_default().extend(&line.records);
            }
        }
        let link = self.account().len() as u64;
        let mut made = 0;
        for (of, records) in say {
            let new: Vec<Hash> = records.into_iter().filter(|r| !stays.has(&of, r)).collect();
            for part in new.chunks(MOST) {
                let line = Line::sign(now.owner, of, link, &part.iter().copied().collect(), me.as_ref())?;
                let bytes = line.encode();
                self.put(&name(&line, &bytes), &bytes)?;
                made += 1;
            }
        }
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::FileDeviceKey;

    fn dev(i: u8) -> FileDeviceKey {
        FileDeviceKey::from_secret([i; 32])
    }
    fn line(by: u8) -> Line {
        Line::sign([9; 32], dev(1).public(), 4, &BTreeSet::from([[3; 32], [5; 32]]), &dev(by)).unwrap()
    }
    fn at(l: &Line) -> (String, Vec<u8>) {
        let b = l.encode();
        (name(l, &b), b)
    }

    #[test]
    fn a_line_has_one_form_and_no_byte_of_it_can_change() {
        let l = line(2);
        let (path, b) = at(&l);
        assert_eq!(Line::decode(&b), Some(l));
        assert!(checked(&b, &[9; 32], &path).is_some());
        assert!(checked(&b, &[8; 32], &path).is_none(), "another account's");
        for i in 0..b.len() {
            let mut other = b.clone();
            other[i] ^= 1;
            let path = Line::decode(&other).map(|l| name(&l, &other)).unwrap_or_default();
            assert!(checked(&other, &[9; 32], &path).is_none(), "byte {i}");
        }
        assert!(Line::decode(&b[..b.len() - 1]).is_none());
        assert!(Line::decode(&[&b[..], &[0]].concat()).is_none());
        // neither unsorted nor twice the same
        let mut odd = line(2);
        odd.records.reverse();
        assert!(Line::decode(&odd.encode()).is_none());
        odd.records = vec![[3; 32]; 2];
        assert!(Line::decode(&odd.encode()).is_none());
        assert!(Line::sign([9; 32], [1; 32], 1, &BTreeSet::new(), &dev(2)).is_err());
    }

    // only what a listed device says, and only of the device it names
    #[test]
    fn what_counts_is_what_listed_devices_say() {
        let now = Signers { owner: [9; 32], root: None, devices: vec![dev(2).public()], ..Default::default() };
        let with = |lines: &[Line]| Signers { left: Stays::of(lines.iter(), &now), ..now.clone() };
        let gone = dev(1).public();
        let s = with(&[line(2)]);
        assert!(s.counts(&gone, || [3; 32]) && s.counts(&gone, || [5; 32]));
        assert!(!s.counts(&gone, || [4; 32]), "not in the line");
        assert!(!s.counts(&dev(3).public(), || [3; 32]), "another device's");
        assert!(s.counts(&dev(2).public(), || unreachable!()), "a listed one is not looked up");
        assert!(!s.accepts(&gone), "nothing new by it");
        assert!(!with(&[line(1)]).counts(&gone, || [3; 32]), "its own line");
        assert!(!with(&[line(3)]).counts(&gone, || [3; 32]), "a stranger's");
        let mut two = line(2);
        two.records = vec![[7; 32]];
        let s = with(&[line(2), two]);
        assert!(s.counts(&gone, || [7; 32]) && s.counts(&gone, || [3; 32]), "all lines together");
    }
}

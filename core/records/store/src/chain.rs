//! Who may write, as a chain of signed links kept on the boxes. A box writes
//! each number once, so two changes made apart do not both land: the second
//! is made again on top of the first.
//!
//! A link is its form, its number, the hash of the one before, whether it must
//! be understood, its kind and what that kind says, with its length. So a kind
//! can be added without a new form: a device that does not know it passes over
//! one that need not be understood, and stops writing at one that must (fail
//! closed). Both count it, so all number the list alike.
use commonty_records::codec::{Reader, Writer};
use commonty_records::{Access, Hash, LogId};

const FORM: &[u8; 4] = b"CRA2";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `log`, written by the device `signer`, starting from `start`
    Admit { log: LogId, signer: [u8; 32], start: Vec<(LogId, u64)> },
    /// only the first `count` batches of `log` count
    Remove { log: LogId, count: u64, last: Hash },
    /// the same for a writer silent too long, who may join again
    SetAside { log: LogId, count: u64, last: Hash },
    /// the checkpoint `id` settled under a list the first box lost, when
    /// exactly `writers` could write
    Vouch { id: Hash, writers: Vec<LogId> },
    /// of a kind this version does not know and may pass over
    Other { kind: u64, said: Vec<u8> },
}

impl Change {
    /// Its kind, whether it must be understood, and what it says
    fn parts(&self) -> (u64, bool, Vec<u8>) {
        let mut w = Writer::default();
        match self {
            Change::Admit { log, signer, start } => {
                w.raw(log);
                w.raw(signer);
                w.varint(start.len() as u64);
                for (l, c) in start {
                    w.raw(l);
                    w.varint(*c);
                }
                (1, true, w.0)
            }
            Change::Remove { log, count, last } | Change::SetAside { log, count, last } => {
                w.raw(log);
                w.varint(*count);
                w.raw(last);
                (if matches!(self, Change::Remove { .. }) { 2 } else { 3 }, true, w.0)
            }
            Change::Vouch { id, writers } => {
                w.raw(id);
                w.varint(writers.len() as u64);
                writers.iter().for_each(|l| w.raw(l));
                (4, false, w.0)
            }
            Change::Other { kind, said } => (*kind, false, said.clone()),
        }
    }

    fn read(kind: u64, said: &[u8]) -> Option<Change> {
        let mut r = Reader(said);
        let change = match kind {
            1 => {
                let log = r.array()?;
                let signer = r.array()?;
                let mut start = Vec::new();
                for _ in 0..r.count(17)? {
                    start.push((r.array()?, r.varint()?));
                }
                Change::Admit { log, signer, start }
            }
            2 => Change::Remove { log: r.array()?, count: r.varint()?, last: r.array()? },
            3 => Change::SetAside { log: r.array()?, count: r.varint()?, last: r.array()? },
            4 => {
                let id = r.array()?;
                let mut writers = Vec::new();
                for _ in 0..r.count(16)? {
                    writers.push(r.array()?);
                }
                Change::Vouch { id, writers }
            }
            _ => return None,
        };
        r.done().then_some(change)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub number: u64,
    pub prev: Hash,
    pub change: Change,
}

impl Link {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, must, said) = self.change.parts();
        let mut w = Writer::default();
        w.raw(FORM);
        w.varint(self.number);
        w.raw(&self.prev);
        w.u8(u8::from(must));
        w.varint(kind);
        w.bytes(&said);
        w.0
    }

    /// None: not a link, or one that says more than this version knows and
    /// must be understood
    pub fn decode(bytes: &[u8]) -> Option<Link> {
        let mut r = Reader(bytes);
        if r.raw(4)? != FORM {
            return None;
        }
        let (number, prev) = (r.varint()?, r.array()?);
        let must = match r.u8()? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let kind = r.varint()?;
        let said = r.bytes()?;
        let change = match Change::read(kind, said) {
            Some(change) => change,
            None if must => return None,
            None => Change::Other { kind, said: said.to_vec() },
        };
        r.done().then_some(Link { number, prev, change })
    }
}

/// The chain as far as a device has taken it
#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub length: u64,
    pub head: Hash,
    pub access: Access,
    /// which device writes each admitted log
    pub signers: std::collections::BTreeMap<LogId, [u8; 32]>,
    /// the logs cut for silence alone
    pub aside: std::collections::BTreeSet<LogId>,
    /// what was passed over
    others: std::collections::BTreeSet<Hash>,
}

/// What a change passed over is told by
fn told(kind: u64, said: &[u8]) -> Hash {
    commonty_records::hash(&[&kind.to_le_bytes()[..], said].concat())
}

impl Chain {
    /// The next link saying `change`
    pub fn next(&self, change: Change) -> Link {
        Link { number: self.length, prev: self.head, change }
    }

    /// Whether no link was passed over
    pub fn understood(&self) -> bool {
        self.others.is_empty()
    }

    /// Whether what `change` says holds already
    pub fn says(&self, change: &Change) -> bool {
        match change {
            Change::Admit { log, .. } => self.signers.contains_key(log),
            Change::Remove { log, .. } | Change::SetAside { log, .. } => self.access.cut(log).is_some(),
            Change::Vouch { id, .. } => self.access.vouched(id).is_some(),
            Change::Other { kind, said } => self.others.contains(&told(*kind, said)),
        }
    }

    /// Takes the next link; false if it does not follow this chain
    pub fn take(&mut self, plain: &[u8]) -> bool {
        let Some(link) = Link::decode(plain) else { return false };
        if link.number != self.length || link.prev != self.head {
            return false;
        }
        match link.change {
            Change::Admit { log, signer, start } => {
                // a log has one writer, for good
                if self.signers.contains_key(&log) {
                    return false;
                }
                self.signers.insert(log, signer);
                self.access.admit(log, start);
            }
            Change::Remove { log, count, last } => self.access.remove(log, count, last),
            Change::SetAside { log, count, last } => {
                if self.access.cut(&log).is_none() {
                    self.aside.insert(log);
                }
                self.access.remove(log, count, last);
            }
            Change::Vouch { id, writers } => self.access.vouch(id, writers),
            Change::Other { kind, said } => {
                self.others.insert(told(kind, &said));
                self.access.pass();
            }
        }
        self.length += 1;
        self.head = commonty_records::hash(plain);
        true
    }
}

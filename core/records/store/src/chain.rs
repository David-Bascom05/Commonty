//! Who may write, as a chain of signed links kept on the boxes. A box writes
//! each number once, so two changes made apart do not both land: the second
//! is made again on top of the first. A link of a kind a device does not know
//! stops it writing (fail closed).
use commonty_records::codec::{Reader, Writer};
use commonty_records::{Access, Hash, LogId};

const MAGIC: &[u8; 4] = b"CRA1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `log`, written by the device `signer`, starting from `start`
    Admit { log: LogId, signer: [u8; 32], start: Vec<(LogId, u64)> },
    /// only the first `count` batches of `log` count
    Remove { log: LogId, count: u64, last: Hash },
    /// the same for a writer silent too long, who may join again
    SetAside { log: LogId, count: u64, last: Hash },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub number: u64,
    pub prev: Hash,
    pub change: Change,
}

impl Link {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.varint(self.number);
        w.raw(&self.prev);
        match &self.change {
            Change::Admit { log, signer, start } => {
                w.u8(1);
                w.raw(log);
                w.raw(signer);
                w.varint(start.len() as u64);
                for (l, c) in start {
                    w.raw(l);
                    w.varint(*c);
                }
            }
            Change::Remove { log, count, last } | Change::SetAside { log, count, last } => {
                w.u8(if matches!(self.change, Change::Remove { .. }) { 2 } else { 3 });
                w.raw(log);
                w.varint(*count);
                w.raw(last);
            }
        }
        w.0
    }

    /// None: not a link this version knows
    pub fn decode(bytes: &[u8]) -> Option<Link> {
        let mut r = Reader(bytes);
        if r.raw(4)? != MAGIC {
            return None;
        }
        let number = r.varint()?;
        let prev = r.array()?;
        let change = match r.u8()? {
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
            _ => return None,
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
}

impl Chain {
    /// The next link saying `change`
    pub fn next(&self, change: Change) -> Link {
        Link { number: self.length, prev: self.head, change }
    }

    /// Whether what `change` says holds already
    pub fn says(&self, change: &Change) -> bool {
        match change {
            Change::Admit { log, .. } => self.signers.contains_key(log),
            Change::Remove { log, .. } | Change::SetAside { log, .. } => self.access.cut(log).is_some(),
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
        }
        self.length += 1;
        self.head = commonty_records::hash(plain);
        true
    }
}

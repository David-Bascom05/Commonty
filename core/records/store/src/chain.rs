//! Who may write, as a chain of signed links kept on the boxes. A box writes
//! each number once, so two changes made apart do not both land: the second
//! is made again on top of the first. A link of a kind a device does not know
//! stops it writing (fail closed).
use commonty_records::codec::{Reader, Writer};
use commonty_records::{Access, Hash, Limits, LogId};

const MAGIC: &[u8; 4] = b"CRA1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `log`, written by the device `signer`, starting from `start`
    Admit { log: LogId, signer: [u8; 32], start: Vec<(LogId, u64)> },
    /// only the first `count` batches of `log` count
    Remove { log: LogId, count: u64, last: Hash },
    /// the same for a writer silent too long, who may join again
    SetAside { log: LogId, count: u64, last: Hash },
    /// what logs admitted from here on may write, for the device `signer`;
    /// none lifts it
    Limit { signer: [u8; 32], limits: Option<Limits> },
}

/// The most logs a limited device may ever be admitted with: each holds up to
/// its limit, so this bounds what it can add
pub const MOST_LOGS: usize = 8;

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
            Change::Limit { signer, limits } => {
                w.u8(4);
                w.raw(signer);
                w.u8(u8::from(limits.is_some()));
                if let Some(l) = limits {
                    w.varint(l.bytes);
                    w.varint(l.tables.len() as u64);
                    for t in &l.tables {
                        w.bytes(t.as_bytes());
                    }
                }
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
            4 => {
                let signer = r.array()?;
                let limits = match r.u8()? {
                    0 => None,
                    1 => {
                        let bytes = r.varint()?;
                        let mut tables = Vec::new();
                        for _ in 0..r.count(1)? {
                            tables.push(r.str()?.to_string());
                        }
                        Some(Limits { tables, bytes })
                    }
                    _ => return None,
                };
                Change::Limit { signer, limits }
            }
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
    /// the devices limited now
    pub limited: std::collections::BTreeMap<[u8; 32], Limits>,
}

impl Chain {
    /// The next link saying `change`
    pub fn next(&self, change: Change) -> Link {
        Link { number: self.length, prev: self.head, change }
    }

    /// Takes the next link, signed by the device `by`; false if it does not
    /// follow this chain. A limited device may only join: anything else it
    /// signs takes its number and changes nothing, so it can neither change
    /// who may write nor stop others changing it.
    pub fn take(&mut self, plain: &[u8], by: &[u8; 32]) -> bool {
        let Some(link) = Link::decode(plain) else { return false };
        if link.number != self.length || link.prev != self.head {
            return false;
        }
        let limited = self.limited.contains_key(by);
        match link.change {
            Change::Admit { log, signer, start } => {
                // a log has one writer, for good: saying it again does nothing
                if !self.signers.contains_key(&log) && (!limited || signer == *by) {
                    self.signers.insert(log, signer);
                    self.access.admit(log, start);
                    if let Some(limits) = self.limited.get(&signer) {
                        self.access.limit(log, limits.clone());
                        if self.signers.values().filter(|s| **s == signer).count() > MOST_LOGS {
                            self.access.remove(log, 0, [0; 32]);
                        }
                    }
                }
            }
            Change::Remove { log, count, last } if !limited => self.access.remove(log, count, last),
            Change::SetAside { log, count, last } if !limited => {
                if self.access.cut(&log).is_none() {
                    self.aside.insert(log);
                }
                self.access.remove(log, count, last);
            }
            // never its own, so whoever limits stays free to
            Change::Limit { signer, limits } if !limited && signer != *by => {
                match limits {
                    Some(l) => self.limited.insert(signer, l),
                    None => self.limited.remove(&signer),
                };
            }
            _ => {}
        }
        self.length += 1;
        self.head = commonty_records::hash(plain);
        true
    }
}

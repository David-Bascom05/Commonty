//! The gate between an app and core (docs/design/layers-proof.md): one
//! decision for every call. Pure, so that what is proved in proofs/code is
//! about the code that runs. No other way from an app to core
#![forbid(unsafe_code)]

/// What an app may ask of core. Keys, the account, the log, repair and
/// other apps have no word here
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Read,
    List,
    Write,
    Remove,
}

/// What an app has left until its next allowance
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub calls: u64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Locked,
    NotYours,
    NoCalls,
    NoRoom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Go(Left),
    No(Why),
}

/// Whether `name` is in `folder`; an empty folder holds nothing
pub fn inside(folder: &[u8], name: &[u8]) -> bool {
    if folder.is_empty() || folder.len() > name.len() {
        return false;
    }
    let mut i = 0;
    while i < folder.len() {
        if folder[i] != name[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Whether two folders can hold no name in common
pub fn apart(a: &[u8], b: &[u8]) -> bool {
    !inside(a, b) && !inside(b, a)
}

/// Whether an app whose folder is `folder` may do `ask` to `name` with
/// `size` bytes, and what it has left then. `now` is the sitting, the number
/// of this unlock, 0 while locked; `made` the one the call was made in: a job
/// left over from before a lock can do nothing after it
pub fn decide(now: u64, made: u64, folder: &[u8], left: Left, ask: Ask, name: &[u8], size: u64) -> Answer {
    if now == 0 || made != now {
        return Answer::No(Why::Locked);
    }
    if !inside(folder, name) {
        return Answer::No(Why::NotYours);
    }
    if left.calls == 0 {
        return Answer::No(Why::NoCalls);
    }
    let bytes = match ask {
        Ask::Write => {
            if size > left.bytes {
                return Answer::No(Why::NoRoom);
            }
            left.bytes - size
        }
        _ => left.bytes,
    };
    Answer::Go(Left { calls: left.calls - 1, bytes })
}

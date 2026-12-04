// Sealed pieces in order (docs/design/email.md, Receiving), as age's STREAM:
// a message is cut into pieces of PIECE bytes, each sealed under the
// message's own key with a nonce of its index and whether it is the last.
// A piece moved, dropped, or taken from another message (another key) does
// not open; a message cut short has no last piece and never finishes.

pub const PIECE: u64 = 1024 * 1024;
// Email Routing's limit
pub const MOST: u64 = 25 * 1024 * 1024;
// a message of MOST bytes, and the empty last piece a stream may end with
pub const MOST_PIECES: u64 = MOST / PIECE + 1;

// 12 bytes: 3 zero, the index big-endian in 8, the last flag in 1
pub fn nonce(index: u64, last: bool) -> [u8; 12] {
    let flag: u8 = if last { 1 } else { 0 };
    [
        0,
        0,
        0,
        (index >> 56) as u8,
        (index >> 48) as u8,
        (index >> 40) as u8,
        (index >> 32) as u8,
        (index >> 24) as u8,
        (index >> 16) as u8,
        (index >> 8) as u8,
        index as u8,
        flag,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening {
    // the index the next piece must have been sealed at
    pub next: u64,
    // the last piece is open: nothing may follow
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    // a piece after the last one
    AfterLast,
    TooMany,
}

pub fn start() -> Opening {
    Opening {
        next: 0,
        done: false,
    }
}

// One more piece opened, at nonce(s.next, last).
pub fn take(s: &Opening, last: bool) -> Result<Opening, Broken> {
    if s.done {
        return Err(Broken::AfterLast);
    }
    if s.next >= MOST_PIECES {
        return Err(Broken::TooMany);
    }
    Ok(Opening {
        next: s.next + 1,
        done: last,
    })
}

// How many pieces a message of `size` bytes is sealed in: full pieces, and
// the rest in the last; an empty message is one empty piece.
pub fn pieces_for(size: u64) -> u64 {
    if size == 0 {
        1
    } else {
        (size - 1) / PIECE + 1
    }
}

pub fn fits(size: u64) -> bool {
    size <= MOST
}

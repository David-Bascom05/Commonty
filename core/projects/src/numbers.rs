//! Issue numbers given offline (docs/design/projects.md, Numbers): a device
//! keeps blocks of a team's numbers that the users Worker signed for it, one
//! block ahead, and takes the next number of a block at once, online or not.
//! A number counts only with a block naming the device that wrote it (the
//! store checks that, P7); where two issues hold one number, one of them is
//! given another (Team::yields).
//! Unique, not in creation order across devices (David, 2026-12-20)
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How many numbers a block holds
pub const BLOCK: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// the team's opaque id, all the Worker knows of it
    pub team: String,
    pub first: u64,
    pub last: u64,
    pub device: String,
    /// the Worker's signature over the rest (names key), hex
    pub sig: String,
}

impl Block {
    /// The bytes the Worker signs
    pub fn signed_bytes(&self) -> Vec<u8> {
        let mut b = b"commonty projects block v1\0".to_vec();
        for part in [self.team.as_bytes(), self.device.as_bytes()] {
            b.extend((part.len() as u32).to_le_bytes());
            b.extend(part);
        }
        b.extend(self.first.to_le_bytes());
        b.extend(self.last.to_le_bytes());
        b
    }
}

/// One device's blocks for one team, and the numbers it used
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Keeper {
    pub blocks: Vec<Block>,
    pub used: BTreeSet<u64>,
}

impl Keeper {
    /// Takes a block the Worker gave; a block for another device, team or an
    /// empty range is refused
    pub fn add(&mut self, b: Block, team: &str, device: &str) -> bool {
        if b.team != team || b.device != device || b.first == 0 || b.last < b.first || b.last - b.first >= 10 * BLOCK {
            return false;
        }
        if self.blocks.iter().any(|x| x.first == b.first) {
            return false;
        }
        self.blocks.push(b);
        self.blocks.sort_by_key(|b| b.first);
        true
    }

    fn free(&self) -> impl Iterator<Item = (u64, &Block)> {
        self.blocks.iter().flat_map(move |b| (b.first..=b.last).filter(move |n| !self.used.contains(n)).map(move |n| (n, b)))
    }

    /// The next number and its block, or none (the issue is `ENG-?` until a
    /// block comes)
    pub fn take(&mut self) -> Option<(u64, Block)> {
        let (n, b) = self.free().next().map(|(n, b)| (n, b.clone()))?;
        self.used.insert(n);
        Some((n, b))
    }

    pub fn left(&self) -> u64 {
        self.free().count() as u64
    }

    /// Ask the Worker for another block while online: one block is kept ahead
    pub fn wants_more(&self) -> bool {
        self.left() <= BLOCK
    }

    /// Blocks fully used are let go
    pub fn tidy(&mut self) {
        let used = &self.used;
        self.blocks.retain(|b| (b.first..=b.last).any(|n| !used.contains(&n)));
        let lo = self.blocks.first().map_or(u64::MAX, |b| b.first);
        self.used.retain(|n| *n >= lo);
    }
}

/// The number's JSON in an issue's `number` register
pub fn claim(n: u64, block: &Block) -> serde_json::Value {
    serde_json::json!({ "n": n, "block": block })
}

/// `ENG-123`, or `ENG-?` with no number yet
pub fn label(prefix: &str, n: Option<u64>) -> String {
    match n {
        Some(n) => format!("{prefix}-{n}"),
        None => format!("{prefix}-?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(first: u64, device: &str) -> Block {
        Block { team: "t".into(), first, last: first + BLOCK - 1, device: device.into(), sig: String::new() }
    }

    #[test]
    fn keeps_one_block_ahead_and_runs_out() {
        let mut k = Keeper::default();
        assert!(k.take().is_none());
        assert!(k.wants_more());
        assert!(!k.add(block(1, "other"), "t", "me"));
        assert!(k.add(block(1, "me"), "t", "me"));
        assert!(k.add(block(21, "me"), "t", "me"));
        assert!(!k.add(block(21, "me"), "t", "me"));
        assert!(!k.wants_more());
        let got: Vec<u64> = (0..11).map(|_| k.take().unwrap().0).collect();
        assert_eq!(got, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 21]);
        assert!(k.wants_more());
        k.tidy();
        assert_eq!(k.blocks.len(), 1);
        assert_eq!(label("ENG", Some(4)), "ENG-4");
        assert_eq!(label("ENG", None), "ENG-?");
    }
}

use crate::boxes::PieceStore;
use crate::piece::{self, BLOCK};
use crate::stripe::{piece_name, Stripe};
use commonty_storage_core::order::Hash;

// A spot check: the checker names a piece and a random block; the box answers
// with that block's bytes and the Merkle path to the piece's root, which the
// owner signed into the stripe record. Hashes alone cannot answer it.
pub struct Answer {
    pub block: Vec<u8>,
    pub path: Vec<Option<Hash>>,
}

pub fn blocks_in(st: &Stripe) -> u64 {
    st.piece_len.div_ceil(BLOCK as u64).max(1)
}

// what an honest box answers, from the piece it holds
pub fn answer(store: &dyn PieceStore, st: &Stripe, index: u32, leaf: u64) -> Option<Answer> {
    let fp = st.fingerprints.get(index as usize)?;
    let name = piece_name(&st.bundle, st.k, st.m, index);
    let hsize = piece::header_size_for(st.piece_len) as u64;
    let head = piece::parse_header(&store.get_range(&name, 0, hsize).ok()?, fp).ok()?;
    let start = leaf.checked_mul(BLOCK as u64)?;
    if start >= head.len.max(1) {
        return None;
    }
    let len = (head.len - start).min(BLOCK as u64);
    let block = store.get_range(&name, hsize + start, len).ok()?;
    Some(Answer {
        block,
        path: piece::merkle_path(&head.blocks, leaf as usize),
    })
}

// the checker's side: needs only the signed record
pub fn check(st: &Stripe, index: u32, leaf: u64, a: &Answer) -> bool {
    let Some(root) = st.roots.get(index as usize) else {
        return false;
    };
    let start = leaf.saturating_mul(BLOCK as u64);
    let want = st.piece_len.saturating_sub(start).min(BLOCK as u64);
    if a.block.len() as u64 != want {
        return false;
    }
    let h = *blake3::hash(&a.block).as_bytes();
    piece::merkle_check(root, &h, leaf as usize, &a.path)
}

// one challenge against one box for one piece; `random` picks the block
pub fn challenge(store: &dyn PieceStore, st: &Stripe, index: u32, random: u64) -> bool {
    let leaf = random % blocks_in(st);
    match answer(store, st, index, leaf) {
        Some(a) => check(st, index, leaf, &a),
        None => false,
    }
}

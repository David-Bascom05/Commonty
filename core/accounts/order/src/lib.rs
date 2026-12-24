//! What the users Worker orders and signs for Git, apart from both so that
//! neither rebuilds with the other: a repository's visibility records
//! (`visibility`) and a ticket's number. commonty-git-core re-exports both.

#![forbid(unsafe_code)]

pub mod visibility;

pub const NUMBER_CONTEXT: &[u8] = b"commonty git number v1\0";

// What the counter signs: the repository's opaque id, the number, and the
// hash of the record it goes to (ticket_subject, without the number). Nothing of its content.
pub fn number_message(rid: &[u8; 16], number: u64, subject_hash: &[u8; 32]) -> Vec<u8> {
    let mut m = NUMBER_CONTEXT.to_vec();
    m.extend_from_slice(rid);
    m.extend_from_slice(&number.to_be_bytes());
    m.extend_from_slice(subject_hash);
    m
}

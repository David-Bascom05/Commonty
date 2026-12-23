// The number counter for Git issues and pull requests (docs/design/git.md,
// Numbers). A repository is known here only by an opaque 16-byte id, and a
// request carries only the hash of the record it is for: the counter learns
// no title, no text, not even which repository. It gives each id's numbers
// one after another and signs each, with the record's hash, under the
// names key; readers take a number only with that signature, and show a
// number two records claim as given twice (commonty-git-core collab.rs).
//
// The last number of each id is stored under `~g:<id>`, read when first
// asked for (a cold start loads nothing of it). Asking takes a device of a
// member account that may still write, at most RATE numbers an hour.

pub const REQUEST_CONTEXT: &[u8] = b"commonty git number request v1\0";

// what a device signs to ask for a number
pub fn request_bytes(rid: &[u8; 16], subject: &[u8; 32], account: &[u8; 32], time: u64) -> Vec<u8> {
    let mut m = REQUEST_CONTEXT.to_vec();
    m.extend_from_slice(rid);
    m.extend_from_slice(subject);
    m.extend_from_slice(account);
    m.extend_from_slice(&time.to_be_bytes());
    m
}

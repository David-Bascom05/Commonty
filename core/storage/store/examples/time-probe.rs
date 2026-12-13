//! Manual operational diagnostic, never a correctness test or expiry override.
use commonty_storage::time_evidence::{collect, verify, Policy};
fn main() -> std::io::Result<()> {
    let policy = Policy::public_default();
    let mut nonce = [0u8; 32];
    getrandom::getrandom(&mut nonce).map_err(|e| std::io::Error::other(e.to_string()))?;
    let evidence = collect(&policy, &nonce)?;
    let bounds = verify(&policy, &nonce, &evidence)?;
    println!("verified {} independent replies: {}..{} Unix seconds", evidence.replies.len(), bounds.lower, bounds.upper);
    Ok(())
}

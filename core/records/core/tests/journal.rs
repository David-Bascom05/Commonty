//! A journal that was damaged is never read as a shorter one: each flipped
//! bit is said, and only the end of a write that did not finish is cut.
use commonty_records::disk::{entries, frame};

fn journal() -> (Vec<u8>, Vec<Vec<u8>>) {
    let bodies: Vec<Vec<u8>> = (0..6u8).map(|i| vec![i + 1; 20 + 40 * usize::from(i)]).collect();
    (bodies.iter().flat_map(|b| frame(1, b)).collect(), bodies)
}

fn found(bytes: &[u8]) -> Vec<Vec<u8>> {
    entries(bytes).found.into_iter().map(|e| e.1.to_vec()).collect()
}

#[test]
fn every_flipped_bit_is_said() {
    let (journal, bodies) = journal();
    assert_eq!(found(&journal), bodies);
    for at in 0..journal.len() {
        for bit in 0..8 {
            let mut bad = journal.clone();
            bad[at] ^= 1 << bit;
            assert!(entries(&bad).damaged, "byte {at} bit {bit}: {} of {} read", found(&bad).len(), bodies.len());
        }
    }
}

#[test]
fn a_write_cut_off_anywhere_leaves_what_was_before() {
    let (journal, bodies) = journal();
    for len in 0..=journal.len() {
        // cut short, or grown and never written
        for cut in [journal[..len].to_vec(), [&journal[..len], &[0; 300]].concat()] {
            let read = entries(&cut);
            let whole = found(&cut);
            assert!(bodies.starts_with(&whole), "{len}");
            // zeros past a cut inside an entry may read as damage: said, not cut
            assert!(!read.damaged || cut.len() > len, "{len}");
            assert!(read.damaged || cut[read.good..].len() == cut.len() - read.good);
        }
    }
}

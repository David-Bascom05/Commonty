//! No answer is never a fact about a piece (src/silent.rs). Each fault the
//! simulator found in main is kept as its smallest run: `mended` ones must
//! pass, `still` ones must fail until they are fixed. Chunk encryption is
//! randomised, so which box holds which piece differs from run to run: every
//! kept run is tried `TRIES` times.
use commonty_sim::{gate_seeds, run_many, run_script, story, Outcome};
use commonty_storage_sim::silent::Step::{Rounds, Save, Silent as Quiet};
use commonty_storage_sim::silent::{How, Kind, Silence, Silent, Step};
use std::sync::Mutex;

const TRIES: u32 = 30;

fn quiet(from: Option<u8>, on: u8, how: How, calls: u8, names: u8, len: u8) -> Step {
    Quiet(Silence { from, on, how, calls, names, len })
}

fn first_failure(steps: &[Step]) -> Option<Outcome<Kind>> {
    (0..TRIES).map(|_| run_script(&Silent::default(), 0, steps, false)).find(|o| o.kind().is_some())
}

fn mended(steps: &[Step]) {
    if let Some(o) = first_failure(steps) {
        panic!("{}", story(0, steps, &o));
    }
}

fn still(kind: Kind, steps: &[Step]) {
    let found = (0..TRIES).any(|_| run_script(&Silent::default(), 0, steps, false).kind() == Some(kind));
    assert!(found, "no longer as found: {kind:?}. Fixed? Make this run `mended`");
}

// A box whose own store did not answer deleted its record of the stripe
#[test]
fn a_box_keeps_what_its_own_store_says_nothing_of() {
    mended(&[
        quiet(Some(3), 3, How::After, 14, 1, 4),
        Save { name: 1, size: 578 },
        Save { name: 1, size: 2952 },
        Rounds,
    ]);
}

// A box called its own good piece damaged because a read went unanswered
#[test]
fn a_read_with_no_answer_is_no_damage() {
    mended(&[Save { name: 2, size: 1986 }, quiet(None, 0, How::Lost, 1, 9, 6), Rounds]);
}

// The owner's record left out a copy on a box that did not serve it
#[test]
fn a_box_that_does_not_serve_its_copy_is_not_signed_away() {
    mended(&[quiet(None, 1, How::Lost, 1, 11, 4), Save { name: 2, size: 961 }]);
}

// Not fixed (main with #478): the device places a piece again, at once, for a
// box that answers nothing at all, not even how much room it has
#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "needs home-loss protection, which places the piece: off in this build")]
fn a_silent_box_has_its_piece_placed_again_at_once() {
    still(
        Kind::CopiedFromSilent,
        &[Save { name: 0, size: 10593 }, quiet(Some(4), 0, How::Landed, 11, 6, 7), Save { name: 0, size: 1785 }],
    );
}

// Not fixed (main with #478): the same for a box that does say how much room
// it has, when reads and its retention authority do not answer
#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "needs home-loss protection, which places the piece: off in this build")]
fn a_box_busy_behind_its_authority_has_its_piece_placed_again_at_once() {
    still(
        Kind::Copied,
        &[
            quiet(None, 1, How::Lost, 9, 9, 4),
            quiet(None, 3, How::Late, 15, 8, 7),
            Save { name: 2, size: 2813 },
            Save { name: 2, size: 2074 },
            Save { name: 2, size: 2850 },
        ],
    );
}

// Any call unanswered in any way, at any time: nothing deleted, signed away or
// called damaged. `Copied` and `CopiedFromSilent` are the two kept above
#[test]
fn nothing_is_lost_for_want_of_an_answer() {
    let wrong = Mutex::new(Vec::new());
    for seeds in gate_seeds(100) {
        run_many(&Silent::default(), seeds, |seed, o| {
            if o.kind().is_some_and(|k| !matches!(k, Kind::Copied | Kind::CopiedFromSilent)) {
                wrong.lock().unwrap().push((seed, o.kind()));
            }
        });
    }
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{wrong:?}");
}


//! What a box may start, and which of its records count, under a device's
//! warrant (docs/design/ci.md, Runs on the box), proved on this code
//! (proofs/code/ci-lean). A run has no link to the app: the warrant is the
//! only authority the box has, so everything it is not sure of is false.

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct StartFacts {
    /// the warrant's signature holds, by a device the repository's owner
    /// lets start runs now: a removed one's warrant starts nothing
    pub signer_counts: bool,
    pub names_this_box: bool,
    /// the box's owner is the repository's, by the account's chain
    pub own_box: bool,
    pub public: bool,
    /// repository, commit and the workflow file's bytes are the warrant's
    pub same_source: bool,
    pub job_listed: bool,
    pub over: bool,
    /// the run is of someone's who has no Write, or follows from one
    pub outsider: bool,
    pub wants_secret: bool,
    /// every secret it wants is listed for this very job
    pub secrets_listed: bool,
}

pub fn may_start(f: StartFacts) -> bool {
    let place = f.own_box || f.public;
    let secrets = !f.wants_secret || (f.secrets_listed && f.own_box && !f.outsider);
    f.signer_counts && f.names_this_box && place && f.same_source && f.job_listed && !f.over && secrets
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct RecordFacts {
    /// the warrant's signature holds, by a device that counted when it was made
    pub signer_counted: bool,
    /// signed by a box the warrant names
    pub by_a_named_box: bool,
    pub own_box: bool,
    /// the warrant's own number is in it: another run of the same commit is
    /// another run
    pub same_run: bool,
    pub same_source: bool,
    pub job_listed: bool,
    pub outsider: bool,
    /// no newer attempt of the job was ordered
    pub newest_attempt: bool,
    /// more than the job's result and check: a release, a package, a push
    pub writes: bool,
    /// that very write is listed for this job
    pub write_listed: bool,
}

/// Whether a record a box signed counts for a reader
pub fn record_counts(f: RecordFacts) -> bool {
    let write = !f.writes || (f.write_listed && f.own_box && !f.outsider);
    f.signer_counted && f.by_a_named_box && f.same_run && f.same_source && f.job_listed && f.newest_attempt && write
}

/// A pack or an order takes the place of the one kept only when it is newer
pub fn replaces(kept: u64, offered: u64) -> bool {
    offered > kept
}

/// A box numbers a job's next attempt by itself only when the last one can
/// have changed nothing outside it. Any other needs a device's order
pub fn box_may_try_again(wants_secret: bool, may_write: bool) -> bool {
    !wants_secret && !may_write
}

#[cfg(test)]
mod tests {
    use super::*;

    // every setting of ten facts
    fn starts() -> impl Iterator<Item = StartFacts> {
        (0u32..1 << 10).map(|n| {
            let b = |i: u32| n >> i & 1 == 1;
            StartFacts {
                signer_counts: b(0), names_this_box: b(1), own_box: b(2), public: b(3), same_source: b(4),
                job_listed: b(5), over: b(6), outsider: b(7), wants_secret: b(8), secrets_listed: b(9),
            }
        })
    }

    #[test]
    fn a_start_is_within_the_warrant() {
        let mut may = 0;
        for f in starts().filter(|f| may_start(*f)) {
            may += 1;
            assert!(f.signer_counts && f.names_this_box && f.same_source && f.job_listed && !f.over, "{f:?}");
            assert!(f.own_box || f.public, "private code only at home: {f:?}");
            assert!(!f.wants_secret || (f.own_box && f.secrets_listed && !f.outsider), "{f:?}");
        }
        // without a secret: 3 places, outsider or not, listed or not; with
        // one: at home, public or not
        assert_eq!(may, 3 * 2 * 2 + 2);
    }

    #[test]
    fn a_record_past_its_warrant_counts_for_nobody() {
        let good = RecordFacts {
            signer_counted: true, by_a_named_box: true, own_box: true, same_run: true, same_source: true, job_listed: true,
            outsider: false, newest_attempt: true, writes: true, write_listed: true,
        };
        assert!(record_counts(good));
        for bad in [
            RecordFacts { signer_counted: false, ..good }, RecordFacts { by_a_named_box: false, ..good },
            RecordFacts { own_box: false, ..good }, RecordFacts { same_run: false, ..good }, RecordFacts { same_source: false, ..good },
            RecordFacts { job_listed: false, ..good }, RecordFacts { outsider: true, ..good },
            RecordFacts { newest_attempt: false, ..good }, RecordFacts { write_listed: false, ..good },
        ] {
            assert!(!record_counts(bad), "{bad:?}");
        }
        // another member's box gives results, and nothing else
        assert!(record_counts(RecordFacts { own_box: false, outsider: true, writes: false, write_listed: false, ..good }));
    }

    #[test]
    fn only_a_newer_one_replaces() {
        assert!(replaces(4, 5) && !replaces(5, 5) && !replaces(5, 4));
        assert!(box_may_try_again(false, false));
        assert!(!box_may_try_again(true, false) && !box_may_try_again(false, true));
    }
}

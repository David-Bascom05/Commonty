use commonty_accounts_core::policy::*;

fn active() -> Policy { Policy { account: [7; 32], revision: 0, status: Status::Active } }

#[test]
fn export_preserves_download_and_security_without_creating_content() {
    let b = advance(active(), 1, Change::Ban { at: 10 }, true).unwrap();
    for p in [Purpose::ContentWrite, Purpose::JobSubmit, Purpose::ManageContent, Purpose::FleetParticipation] {
        assert!(!allows(b.status, p, 10));
        assert!(!allows(b.status, p, u64::MAX));
    }
    for p in [Purpose::ReadExisting, Purpose::InternalRepair] {
        assert!(allows(b.status, p, 10 + EXPORT_SECONDS - 1));
        assert!(!allows(b.status, p, 10 + EXPORT_SECONDS));
    }
    assert!(allows(b.status, Purpose::CredentialMaintenance, u64::MAX));
}

#[test]
fn extension_wins_against_old_delete_proposal_and_never_restores_writes() {
    let b = advance(active(), 1, Change::Ban { at: 10 }, true).unwrap();
    let e = advance(b, 2, Change::Extend { deadline: 10 + 2 * EXPORT_SECONDS }, true).unwrap();
    assert_eq!(advance(e, 2, Change::Purge { at: 10 + EXPORT_SECONDS }, true), Err(Refused::Revision));
    assert_eq!(advance(e, 3, Change::Purge { at: 10 + EXPORT_SECONDS }, true), Err(Refused::Deadline));
    assert!(allows(e.status, Purpose::ReadExisting, 10 + EXPORT_SECONDS));
    assert!(!allows(e.status, Purpose::ContentWrite, 10 + EXPORT_SECONDS));
}

#[test]
fn terminal_purge_refuses_later_promises_and_unsigned_or_replayed_decisions() {
    let b = advance(active(), 1, Change::Ban { at: 10 }, true).unwrap();
    let p = advance(b, 2, Change::Purge { at: 10 + EXPORT_SECONDS }, true).unwrap();
    assert_eq!(advance(p, 3, Change::Extend { deadline: u64::MAX }, true), Err(Refused::Purged));
    assert_eq!(advance(b, 2, Change::Purge { at: 10 + EXPORT_SECONDS }, false), Err(Refused::NotAdmin));
    assert_eq!(advance(b, 1, Change::Ban { at: 10 }, true), Err(Refused::Revision));
    assert_eq!(advance(active(), 1, Change::Ban { at: u64::MAX }, true), Err(Refused::Overflow));
    assert!(!allows(p.status, Purpose::ReadExisting, u64::MAX));
}

// ---- whatever is decided, in any order (proofs/model/Accounts/Export.lean
// says these of the model; here they are asked of the code) ----

use proptest::prelude::*;

const PURPOSES: [Purpose; 7] = [
    Purpose::ReadExisting,
    Purpose::ContentWrite,
    Purpose::CredentialMaintenance,
    Purpose::InternalRepair,
    Purpose::JobSubmit,
    Purpose::ManageContent,
    Purpose::FleetParticipation,
];

// times near the ends of the ban's month, and of the numbers
fn time() -> impl Strategy<Value = u64> {
    prop_oneof![
        0..4u64,
        EXPORT_SECONDS - 2..EXPORT_SECONDS + 4,
        2 * EXPORT_SECONDS - 2..2 * EXPORT_SECONDS + 4,
        u64::MAX - EXPORT_SECONDS - 2..=u64::MAX,
    ]
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        time().prop_map(|at| Change::Ban { at }),
        time().prop_map(|deadline| Change::Extend { deadline }),
        time().prop_map(|at| Change::Purge { at }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    // any decisions for a few accounts, mostly the next one and sometimes a
    // stale or a made-up one
    #[test]
    fn whatever_is_decided_a_ban_only_holds_longer_or_ends_in_purge(
        steps in prop::collection::vec((0..3u8, -1i8..3, change(), prop::bool::weighted(0.85), time()), 0..24),
    ) {
        let mut policies: Vec<Policy> = Vec::new();
        for (who, off, change, admin, now) in steps {
            let target = [who; 32];
            let old = current(&policies, &target);
            let others: Vec<Policy> = policies.iter().filter(|p| p.account != target).copied().collect();
            let seq = old.revision.wrapping_add(1).wrapping_add_signed(i64::from(off.min(1)) - i64::from(off == 2));
            let taken = apply(&mut policies, &Entry { signer: [9; 32], target, seq, change }, admin);
            let new = current(&policies, &target);
            prop_assert_eq!(policies.iter().filter(|p| p.account != target).copied().collect::<Vec<_>>(), others);
            match taken {
                Err(_) => prop_assert_eq!(new, old),
                Ok(()) => {
                    prop_assert!(admin && seq == old.revision + 1);
                    prop_assert_eq!(new.revision, seq);
                    match (old.status, new.status) {
                        (Status::Active, Status::Export { since, deadline }) => {
                            prop_assert_eq!(change, Change::Ban { at: since });
                            prop_assert_eq!(deadline, since + EXPORT_SECONDS);
                        }
                        (Status::Export { since: a, deadline: d }, Status::Export { since: b, deadline: e }) => {
                            prop_assert!(a == b && e > d);
                        }
                        (Status::Export { since: a, deadline: d }, Status::Purged { since: b, deadline: e }) => {
                            let in_time = matches!(change, Change::Purge { at } if at >= d);
                            prop_assert!(a == b && d == e && in_time);
                        }
                        (old, new) => prop_assert!(false, "{old:?} became {new:?}"),
                    }
                }
            }
            for purpose in PURPOSES {
                let allowed = allows(new.status, purpose, now);
                let want = match (new.status, purpose) {
                    (Status::Active, _) | (_, Purpose::CredentialMaintenance) => true,
                    (Status::Export { deadline, .. }, Purpose::ReadExisting | Purpose::InternalRepair) => now < deadline,
                    _ => false,
                };
                prop_assert_eq!(allowed, want, "{:?} {:?} at {}", new.status, purpose, now);
            }
        }
    }

    // a box that is retired or revoked never takes part again
    #[test]
    fn a_retired_or_revoked_box_stays_so(
        steps in prop::collection::vec((0..4u8, any::<bool>()), 0..16),
    ) {
        use commonty_accounts_core::admission::{ban, participating, transition, Change as C, Lifecycle};
        let mut state = Lifecycle::Active;
        for (step, by) in steps {
            let ended = matches!(state, Lifecycle::Retired | Lifecycle::Revoked);
            let next = match step {
                3 => ban(state, by),
                n => transition(state, [C::Pause, C::Retire, C::Resume][n as usize], by).unwrap_or(state),
            };
            prop_assert!(by || next == state);
            prop_assert!(!ended || next == state);
            prop_assert!(!(ended && participating(next)));
            state = next;
        }
    }
}

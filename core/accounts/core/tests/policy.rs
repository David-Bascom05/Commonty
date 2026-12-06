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

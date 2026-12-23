use commonty_pages_core::access::*;

fn w(n: u8) -> Who {
    [n; 32]
}
fn b(n: u8) -> BoundaryId {
    [n; 16]
}
fn g(who: u8, kind: Kind, level: Level) -> Grant {
    Grant { who: w(who), kind, level }
}

// a family section (1) owned by 1, with 2 editing and 3 viewing; a sub-page
// boundary (2) under it that inherits
fn family() -> Boundaries {
    let mut t = Boundaries::default();
    t.add(Boundary { id: b(1), parent: None, inherit: true, owner: w(1), grants: vec![g(2, Kind::Person, Level::Edit), g(3, Kind::Person, Level::View)] }).unwrap();
    t.add(Boundary { id: b(2), parent: Some(b(1)), inherit: true, owner: w(1), grants: vec![] }).unwrap();
    t
}

#[test]
fn sub_pages_inherit_their_parents_people() {
    let t = family();
    assert_eq!(t.reach(&b(2), &w(2)), Some(Level::Edit));
    assert_eq!(t.reach(&b(2), &w(3)), Some(Level::View));
    assert_eq!(t.reach(&b(2), &w(9)), None);
    assert_eq!(t.holders(&b(2)), [w(1), w(2), w(3)].into_iter().collect());
}

#[test]
fn sharing_a_sub_page_further_reaches_only_it() {
    let mut t = family();
    t.grant(&b(2), &w(1), g(4, Kind::Person, Level::Comment)).unwrap();
    assert_eq!(t.reach(&b(2), &w(4)), Some(Level::Comment));
    assert_eq!(t.reach(&b(1), &w(4)), None);
    // they see it at the top of Shared with me, not under a parent they cannot open
    assert_eq!(t.sidebar_parent(&b(2), &w(4)), None);
    assert_eq!(t.sidebar_parent(&b(2), &w(3)), Some(b(1)));
}

// T2: a restricted sub-page leaves the parent-only readers' key set, so it
// moves to an epoch they never get, and nobody can place it under the parent
// who cannot open it
#[test]
fn a_restricted_sub_page_drops_parent_only_readers_and_moves_its_epoch() {
    let before = family();
    let mut after = before.clone();
    after.restrict(&b(2), &w(1), &[g(2, Kind::Person, Level::Edit)]).unwrap();
    assert_eq!(after.reach(&b(2), &w(3)), None);
    assert_eq!(after.reach(&b(1), &w(3)), Some(Level::View));
    assert!(!after.holders(&b(2)).contains(&w(3)));
    assert!(Boundaries::needs_new_epoch(&before, &after, &b(2)));
    assert!(!Boundaries::needs_new_epoch(&before, &after, &b(1)));
}

// T3: removing someone from a section moves the epoch of every boundary that
// inherits from it, and of nothing restricted below it
#[test]
fn removing_a_member_moves_every_inheriting_boundary_below() {
    let mut t = family();
    t.add(Boundary { id: b(3), parent: Some(b(2)), inherit: true, owner: w(1), grants: vec![] }).unwrap();
    t.add(Boundary { id: b(4), parent: Some(b(1)), inherit: false, owner: w(1), grants: vec![] }).unwrap();
    let before = t.clone();
    t.ungrant(&b(1), &w(1), &w(3)).unwrap();
    for id in t.affected(&b(1)) {
        assert!(Boundaries::needs_new_epoch(&before, &t, &id) || id == b(4));
    }
    assert_eq!(t.affected(&b(1)), vec![b(1), b(2), b(3)]);
    assert!(!Boundaries::needs_new_epoch(&before, &t, &b(4)));
}

#[test]
fn nobody_shares_above_their_own_level_or_without_full_access() {
    let mut t = family();
    assert_eq!(t.grant(&b(1), &w(2), g(5, Kind::Person, Level::View)), Err(Refused::NotFull));
    t.grant(&b(1), &w(1), g(6, Kind::Person, Level::Full)).unwrap();
    t.grant(&b(1), &w(6), g(7, Kind::Person, Level::Full)).unwrap();
    assert_eq!(t.ungrant(&b(1), &w(6), &w(1)), Err(Refused::Owner));
    // anyone may leave
    t.ungrant(&b(1), &w(3), &w(3)).unwrap();
    assert_eq!(t.reach(&b(1), &w(3)), None);
}

// T19: a guest is given at most edit and never creates, shares or publishes
#[test]
fn guests_edit_what_is_shared_with_them_and_create_nothing() {
    let mut t = family();
    assert_eq!(t.grant(&b(2), &w(1), g(8, Kind::Guest, Level::Full)), Err(Refused::GuestAboveEdit));
    t.grant(&b(2), &w(1), g(8, Kind::Guest, Level::Edit)).unwrap();
    let l = t.reach(&b(2), &w(8));
    let k = t.kind_of(&b(2), &w(8));
    assert!(allows(l, k, Action::Edit));
    for a in [Action::Create, Action::Share, Action::Restrict, Action::Publish, Action::Delete] {
        assert!(!allows(l, k, a), "{a:?}");
    }
}

// restricting keeps people only by the rules of sharing: never above the
// restricter's level, a guest at most edit, and nothing changes when one fails
#[test]
fn restricting_keeps_people_only_by_the_rules_of_sharing() {
    let mut t = family();
    t.grant(&b(2), &w(1), g(6, Kind::Person, Level::Full)).unwrap();
    let before = t.clone();
    assert_eq!(t.restrict(&b(2), &w(6), &[g(8, Kind::Guest, Level::Full)]), Err(Refused::GuestAboveEdit));
    assert_eq!(t, before);
    let mut t2 = family();
    t2.add(Boundary { id: b(5), parent: None, inherit: true, owner: w(1), grants: vec![g(9, Kind::Person, Level::Full)] }).unwrap();
    t2.add(Boundary { id: b(6), parent: Some(b(5)), inherit: true, owner: w(1), grants: vec![] }).unwrap();
    // Full is the top level, so "above" can only be tried through a guest; a
    // commenter cannot restrict at all
    t2.grant(&b(6), &w(9), g(10, Kind::Person, Level::Comment)).unwrap();
    assert_eq!(t2.restrict(&b(6), &w(10), &[]), Err(Refused::NotFull));
    t.restrict(&b(2), &w(6), &[g(8, Kind::Guest, Level::Edit)]).unwrap();
    assert_eq!(t.reach(&b(2), &w(8)), Some(Level::Edit));
}

#[test]
fn a_boundary_cannot_be_its_own_ancestor() {
    let mut t = family();
    let r = t.add(Boundary { id: b(1), parent: Some(b(2)), inherit: true, owner: w(1), grants: vec![] });
    assert_eq!(r, Err(Refused::ParentCycle));
}

#[test]
fn levels_are_the_access_ladder() {
    for l in [Level::View, Level::Comment, Level::Edit, Level::Full] {
        assert_eq!(from_rung(rung(l)), l);
    }
}

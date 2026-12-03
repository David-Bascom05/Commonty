use commonty_accounts_core::log::Key;
use commonty_accounts_core::org::{
    act, family, keys_for, may, member_of, new_org, owners, rank, things_leave, work, Op, Org,
    Refused, Removers, Role, Settings, StorageMode,
};
use proptest::prelude::*;

fn key(i: u8) -> Key {
    [i; 32]
}

fn view(o: &Org) -> String {
    format!("{o:?}")
}

#[test]
fn presets() {
    let f = family();
    assert_eq!(f.storage, StorageMode::Shared);
    assert!(things_leave(&f));
    assert_eq!(f.removers, Removers::Owners);
    let w = work();
    assert_eq!(w.storage, StorageMode::Owners);
    assert!(!things_leave(&w));
    assert_eq!(w.removers, Removers::OwnersAndAdmins);
}

#[test]
fn family_and_work_removal() {
    let (owner, admin, member) = (key(1), key(2), key(3));
    for (settings, admin_removes) in [(family(), false), (work(), true)] {
        let mut o = new_org(owner, settings);
        act(&mut o, &owner, &Op::Add(admin, Role::Admin)).unwrap();
        act(&mut o, &owner, &Op::Add(member, Role::Member)).unwrap();
        let r = act(&mut o, &admin, &Op::Remove(member));
        assert_eq!(r.is_ok(), admin_removes);
        // anyone may leave; the last owner may not
        let mut o2 = o.clone();
        act(&mut o2, &admin, &Op::Leave).unwrap();
        assert_eq!(act(&mut o2, &owner, &Op::Leave), Err(Refused::LastOwner));
        assert_eq!(
            act(&mut o2, &owner, &Op::SetRole(owner, Role::Member)),
            Err(Refused::LastOwner)
        );
        // admins change other roles and settings; only owners touch ownership
        let mut o3 = new_org(owner, settings);
        act(&mut o3, &owner, &Op::Add(admin, Role::Admin)).unwrap();
        act(&mut o3, &owner, &Op::Add(member, Role::Owner)).unwrap();
        let guest = key(4);
        assert_eq!(
            act(&mut o3, &admin, &Op::Add(guest, Role::Owner)),
            Err(Refused::NotAllowed)
        );
        act(&mut o3, &admin, &Op::Add(guest, Role::Guest)).unwrap();
        act(&mut o3, &admin, &Op::SetRole(guest, Role::Member)).unwrap();
        assert_eq!(
            act(&mut o3, &admin, &Op::SetRole(member, Role::Guest)),
            Err(Refused::NotAllowed)
        );
        assert_eq!(
            act(&mut o3, &admin, &Op::SetRole(admin, Role::Owner)),
            Err(Refused::NotAllowed)
        );
        assert_eq!(
            act(&mut o3, &admin, &Op::SetRole(guest, Role::Owner)),
            Err(Refused::NotAllowed)
        );
        assert_eq!(
            act(&mut o3, &admin, &Op::Remove(member)),
            Err(Refused::NotAllowed)
        );
        // an owner hands ownership over, then steps down
        act(&mut o3, &owner, &Op::SetRole(guest, Role::Owner)).unwrap();
        act(&mut o3, &owner, &Op::SetRole(owner, Role::Member)).unwrap();
        act(&mut o3, &admin, &Op::Configure(work())).unwrap();
        assert_eq!(act(&mut o3, &admin, &Op::Delete), Err(Refused::NotAllowed));
        assert_eq!(act(&mut o3, &owner, &Op::Delete), Err(Refused::NotAllowed));
        assert_eq!(act(&mut o3, &guest, &Op::Delete), Ok(()));
    }
}

#[test]
fn leaving_changes_the_keys() {
    let (owner, m) = (key(1), key(2));
    let mut o = new_org(owner, family());
    act(&mut o, &owner, &Op::Add(m, Role::Member)).unwrap();
    assert_eq!(keys_for(&o, &m), Some(0));
    act(&mut o, &m, &Op::Leave).unwrap();
    assert_eq!(keys_for(&o, &m), None);
    assert_eq!(keys_for(&o, &owner), Some(1));
}

fn role() -> impl Strategy<Value = Role> {
    prop::sample::select(vec![Role::Owner, Role::Admin, Role::Member, Role::Guest])
}

fn settings() -> impl Strategy<Value = Settings> {
    prop::sample::select(vec![family(), work()])
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        Just(Op::Write),
        (0u8..6, role()).prop_map(|(k, r)| Op::Add(key(k), r)),
        (0u8..6, role()).prop_map(|(k, r)| Op::SetRole(key(k), r)),
        (0u8..6).prop_map(|k| Op::Remove(key(k))),
        Just(Op::Leave),
        settings().prop_map(Op::Configure),
        Just(Op::Delete),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn roles_hold(start in settings(), steps in prop::collection::vec((0u8..6, op()), 1..50)) {
        let mut o = new_org(key(0), start);
        // keys that left, and the epoch they left at
        let mut gone: Vec<(Key, u64)> = vec![];
        for (who, op) in &steps {
            let actor = key(*who);
            let before = view(&o);
            let role = member_of(&o.members, &actor).map(|i| o.members[i].role);
            let epoch = o.epoch;
            let was: Vec<Key> = o.members.iter().map(|m| m.key).collect();
            let roles_before: Vec<(Key, Role)> = o.members.iter().map(|m| (m.key, m.role)).collect();
            let r = act(&mut o, &actor, op);
            let role_after = |k: &Key| member_of(&o.members, k).map(|i| o.members[i].role);
            if role != Some(Role::Owner) {
                // a non-owner never makes an owner, nor demotes or removes one
                for m in &o.members {
                    if m.role == Role::Owner {
                        prop_assert!(roles_before.contains(&(m.key, Role::Owner)));
                    }
                }
                for (k, r0) in &roles_before {
                    if *r0 == Role::Owner && *k != actor {
                        prop_assert_eq!(role_after(k), Some(Role::Owner));
                    }
                }
            }
            // nobody raises their own role
            if let (Some(r0), Some(r1)) = (role, role_after(&actor)) {
                prop_assert!(rank(r1) <= rank(r0));
            }
            if r.is_err() {
                prop_assert_eq!(view(&o), before.clone());
            }
            match role {
                None => prop_assert_eq!(r, Err(Refused::NotMember)),
                Some(Role::Guest) => {
                    // a guest changes nothing but its own membership
                    if !matches!(op, Op::Leave) {
                        prop_assert!(r.is_err());
                        prop_assert_eq!(view(&o), before.clone());
                    }
                }
                Some(role) => {
                    if r.is_ok() {
                        prop_assert!(may(role, op, &o.settings) || matches!(op, Op::Configure(_)));
                    }
                    if matches!(op, Op::Delete) {
                        prop_assert_eq!(r.is_ok(), role == Role::Owner);
                    }
                }
            }
            prop_assert!(owners(&o.members) >= 1);
            // a member who leaves, any way, takes no later keys
            for k in &was {
                if member_of(&o.members, k).is_none() {
                    prop_assert!(o.epoch > epoch);
                    gone.push((*k, epoch));
                }
            }
            for (k, _) in &gone {
                if let Some(e) = keys_for(&o, k) {
                    // only by being added again
                    prop_assert!(matches!(op, Op::Add(a, _) if a == k) || member_of(&o.members, k).is_some());
                    prop_assert_eq!(e, o.epoch);
                }
            }
            gone.retain(|(k, _)| member_of(&o.members, k).is_none());
        }
    }
}

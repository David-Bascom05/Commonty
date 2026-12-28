use commonty_accounts_core::access::{
    act, allows, belongs, holds, keys_for, keyset_of, level, new_access, rung_at, rung_level,
    sections, Access, Grant, Kind, Op, Refused, Rung, Service, Where, Who, FOUNDED, SERVICES,
};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::org::{owners, Role};
use proptest::prelude::*;

fn key(i: u8) -> Key {
    [i; 32]
}

const REPO: [u8; 32] = [0xaa; 32];
const ALBUM: [u8; 32] = [0xbb; 32];

fn run(a: &mut Access, actor: &Key, op: Op) -> Result<(), Refused> {
    act(a, actor, &op, 0, &[])
}

fn grant(who: Who, rung: Rung, at: Where) -> Op {
    Op::Grant(Grant { who, rung, at })
}

fn epoch(a: &Access, at: Where) -> u64 {
    a.keys.iter().find(|k| k.at == at).map(|k| k.epoch).unwrap()
}

fn has_set(a: &Access, at: Where) -> bool {
    a.keys.iter().any(|k| k.at == at)
}

#[test]
fn roles_are_default_rungs() {
    let (o, ad, m, g) = (key(1), key(2), key(3), key(4));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(ad, Role::Admin)).unwrap();
    run(&mut a, &o, Op::Add(m, Role::Member)).unwrap();
    run(&mut a, &o, Op::Add(g, Role::Guest)).unwrap();
    let repo = Where::Thing(Service::Git, REPO);
    assert_eq!(rung_at(&a, &o, &repo), Some(Rung::Owner));
    assert_eq!(rung_at(&a, &ad, &repo), Some(Rung::Manage));
    assert_eq!(rung_at(&a, &m, &Where::Everything), Some(Rung::Write));
    assert_eq!(rung_at(&a, &g, &repo), Some(Rung::Read));
    assert!(!allows(&a, &g, &repo, Rung::Comment));
    assert!(allows(&a, &m, &repo, Rung::Write));
    assert_eq!(rung_at(&a, &key(9), &repo), None);
}

#[test]
fn contractor_sees_git_only() {
    let (o, c) = (key(1), key(5));
    let mut a = new_access(o, Kind::Work, 0);
    run(
        &mut a,
        &o,
        grant(Who::Person(c), Rung::Write, Where::Service(Service::Git)),
    )
    .unwrap();
    assert!(belongs(&a, &c));
    assert_eq!(sections(&a, &c), vec![Service::Git]);
    assert!(allows(
        &a,
        &c,
        &Where::Thing(Service::Git, REPO),
        Rung::Write
    ));
    assert!(!allows(
        &a,
        &c,
        &Where::Thing(Service::Files, REPO),
        Rung::Read
    ));
    let ks = keys_for(&a, &c);
    assert_eq!(ks.len(), 1);
    assert_eq!(ks[0].at, Where::Service(Service::Git));
    // owner holds every service's keys
    assert_eq!(keys_for(&a, &o).len(), FOUNDED);
}

#[test]
fn a_thing_grant_makes_its_own_keys() {
    let (o, f) = (key(1), key(6));
    let mut a = new_access(o, Kind::Personal, 0);
    let album = Where::Thing(Service::Photos, ALBUM);
    run(&mut a, &o, grant(Who::Person(f), Rung::Comment, album)).unwrap();
    assert_eq!(keyset_of(&a, Service::Photos, &ALBUM).at, album);
    assert_eq!(
        keyset_of(&a, Service::Photos, &REPO).at,
        Where::Service(Service::Photos)
    );
    let ks = keys_for(&a, &f);
    assert_eq!(ks.len(), 1);
    assert_eq!(ks[0].at, album);
    assert!(!holds(&a, &f, &Where::Service(Service::Photos)));
    assert!(holds(&a, &o, &album));
}

#[test]
fn ungrant_moves_only_the_lost_keys() {
    let (o, f, m) = (key(1), key(6), key(3));
    let mut a = new_access(o, Kind::Personal, 0);
    run(&mut a, &o, Op::Add(m, Role::Member)).unwrap();
    let album = Where::Thing(Service::Photos, ALBUM);
    run(&mut a, &o, grant(Who::Person(f), Rung::Write, album)).unwrap();
    // lowering keeps Read: no key moves
    let e = epoch(&a, album);
    run(&mut a, &o, grant(Who::Person(f), Rung::Read, album)).unwrap();
    assert_eq!(epoch(&a, album), e);
    let photos = epoch(&a, Where::Service(Service::Photos));
    run(&mut a, &o, Op::Ungrant(Who::Person(f), album)).unwrap();
    // its last grant gone, the album's set goes; the service's stays
    assert!(!has_set(&a, album));
    assert_eq!(epoch(&a, Where::Service(Service::Photos)), photos);
    assert!(keys_for(&a, &f).is_empty());
    assert!(!belongs(&a, &f));
    // granted again, it comes back above every epoch used
    let next = a.next_epoch;
    run(&mut a, &o, grant(Who::Person(f), Rung::Read, album)).unwrap();
    assert!(epoch(&a, album) >= next && epoch(&a, album) > e);
    // removing a member moves every set they held
    let before = a.clone();
    run(&mut a, &o, Op::Remove(m)).unwrap();
    for k in &a.keys {
        assert!(k.epoch >= before.next_epoch);
    }
}

#[test]
fn removing_takes_every_grant_and_team() {
    let (o, ad, p) = (key(1), key(2), key(7));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(ad, Role::Admin)).unwrap();
    run(&mut a, &ad, Op::AddTeam(b"Design".to_vec())).unwrap();
    run(&mut a, &ad, Op::Join(0, p)).unwrap();
    run(
        &mut a,
        &ad,
        grant(Who::Team(0), Rung::Write, Where::Service(Service::Files)),
    )
    .unwrap();
    run(
        &mut a,
        &ad,
        grant(Who::Person(p), Rung::Read, Where::Thing(Service::Git, REPO)),
    )
    .unwrap();
    assert_eq!(
        rung_at(&a, &p, &Where::Thing(Service::Files, REPO)),
        Some(Rung::Write)
    );
    run(&mut a, &ad, Op::Remove(p)).unwrap();
    assert!(!belongs(&a, &p));
    assert!(keys_for(&a, &p).is_empty());
    assert!(epoch(&a, Where::Service(Service::Files)) >= FOUNDED as u64);
    assert!(!has_set(&a, Where::Thing(Service::Git, REPO)));
    assert_eq!(epoch(&a, Where::Service(Service::Git)), 1);
    // the team stays, without them
    assert_eq!(a.teams.len(), 1);
}

#[test]
fn nobody_raises_themselves() {
    let (o, ad, c) = (key(1), key(2), key(5));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(ad, Role::Admin)).unwrap();
    run(&mut a, &ad, Op::AddTeam(b"Ops".to_vec())).unwrap();
    assert_eq!(run(&mut a, &ad, Op::Join(0, ad)), Err(Refused::Itself));
    assert_eq!(
        run(
            &mut a,
            &ad,
            grant(Who::Person(ad), Rung::Manage, Where::Everything)
        ),
        Err(Refused::Itself)
    );
    // a Manage grant on Git hands out up to Manage, on Git only
    run(
        &mut a,
        &ad,
        grant(Who::Person(c), Rung::Manage, Where::Service(Service::Git)),
    )
    .unwrap();
    let d = key(8);
    assert!(run(
        &mut a,
        &c,
        grant(
            Who::Person(d),
            Rung::Write,
            Where::Thing(Service::Git, REPO)
        )
    )
    .is_ok());
    assert_eq!(
        run(
            &mut a,
            &c,
            grant(Who::Person(d), Rung::Write, Where::Service(Service::Files))
        ),
        Err(Refused::NotAllowed)
    );
    assert_eq!(
        run(
            &mut a,
            &c,
            grant(Who::Person(d), Rung::Owner, Where::Service(Service::Git))
        ),
        Err(Refused::NotAllowed)
    );
    // nor roles
    assert!(run(&mut a, &c, Op::Add(key(9), Role::Member)).is_err());
    // the admin may not make an owner
    assert!(run(&mut a, &ad, Op::SetRole(ad, Role::Owner)).is_err());
}

#[test]
fn last_owner_stays() {
    let o = key(1);
    let mut a = new_access(o, Kind::Family, 0);
    assert_eq!(run(&mut a, &o, Op::Leave), Err(Refused::LastOwner));
    assert_eq!(
        run(&mut a, &o, Op::SetRole(o, Role::Member)),
        Err(Refused::LastOwner)
    );
    assert_eq!(owners(&a.org.members), 1);
}

#[test]
fn close_stops_everything() {
    let (o, m) = (key(1), key(3));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(m, Role::Member)).unwrap();
    assert_eq!(run(&mut a, &m, Op::Close), Err(Refused::NotAllowed));
    run(&mut a, &o, Op::Close).unwrap();
    assert!(!allows(&a, &o, &Where::Everything, Rung::Read));
    assert!(keys_for(&a, &m).is_empty());
    assert_eq!(
        run(&mut a, &o, Op::Add(key(4), Role::Member)),
        Err(Refused::Closed)
    );
}

fn where_of(n: u8) -> Where {
    let svc = [Service::Files, Service::Git, Service::Photos][(n % 3) as usize];
    match n % 7 {
        0 => Where::Everything,
        1 | 2 => Where::Service(svc),
        _ => Where::Thing(svc, [n % 3 + 0xa0; 32]),
    }
}

fn rung_of(n: u8) -> Rung {
    [
        Rung::Read,
        Rung::Comment,
        Rung::Write,
        Rung::Manage,
        Rung::Owner,
    ][(n % 5) as usize]
}

fn role_of_n(n: u8) -> Role {
    [Role::Owner, Role::Admin, Role::Member, Role::Guest][(n % 4) as usize]
}

fn op_of(kind: u8, k: u8, x: u8, y: u8) -> Op {
    let p = key(k % 6 + 1);
    let who = if x % 3 == 0 {
        Who::Team((y % 2) as u64)
    } else {
        Who::Person(p)
    };
    match kind % 12 {
        0 => Op::Add(p, role_of_n(x)),
        1 => Op::SetRole(p, role_of_n(x)),
        2 => Op::Remove(p),
        3 => Op::Leave,
        4 | 5 => grant(who, rung_of(y), where_of(x)),
        6 => Op::Ungrant(who, where_of(x)),
        7 => Op::AddTeam(vec![b'a' + y % 3]),
        8 => Op::DropTeam((y % 2) as u64),
        9 => Op::Join((y % 2) as u64, p),
        10 => Op::Part((y % 2) as u64, p),
        _ => Op::Succeed,
    }
}

// an owner, an admin, a member, a guest, two teams with people and grants
fn start() -> Access {
    let (o, ad) = (key(1), key(2));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(ad, Role::Admin)).unwrap();
    run(&mut a, &o, Op::Add(key(3), Role::Member)).unwrap();
    run(&mut a, &o, Op::Add(key(4), Role::Guest)).unwrap();
    run(&mut a, &o, Op::AddTeam(b"t0".to_vec())).unwrap();
    run(&mut a, &o, Op::AddTeam(b"t1".to_vec())).unwrap();
    run(&mut a, &o, Op::Join(0, key(5))).unwrap();
    run(&mut a, &o, Op::Join(1, key(6))).unwrap();
    run(&mut a, &o, Op::Join(1, ad)).unwrap();
    run(&mut a, &o, grant(Who::Team(0), Rung::Write, where_of(4))).unwrap();
    run(&mut a, &o, grant(Who::Team(1), Rung::Comment, where_of(1))).unwrap();
    run(
        &mut a,
        &o,
        grant(Who::Person(key(6)), Rung::Manage, where_of(2)),
    )
    .unwrap();
    a
}

fn all_places() -> Vec<Where> {
    (0..21u8).map(where_of).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    // 9, 10, 11, 12 over random runs: keys only for what reaches, a lost set
    // moves on, nobody raises themselves, an owner always stays
    #[test]
    fn access_rules_hold(steps in prop::collection::vec((0u8..6, any::<u8>(), any::<u8>(), any::<u8>(), any::<u8>()), 1..60)) {
        let mut a = start();
        let people: Vec<Key> = (1..=6).map(key).collect();
        for (signer, kind, k, x, y) in steps {
            // the owner and the admin sign most, so most changes go through
            let actor = key(if signer < 2 { 1 } else if signer < 4 { 2 } else { signer - 1 });
            let op = if kind % 12 == 6 && !a.grants.is_empty() {
                let g = a.grants[y as usize % a.grants.len()];
                Op::Ungrant(g.who, g.at)
            } else {
                op_of(kind, k, x, y)
            };
            let before = a.clone();
            let r = act(&mut a, &actor, &op, 0, &[]);
            if r.is_err() {
                prop_assert_eq!(format!("{:?}", before), format!("{:?}", a));
                continue;
            }
            prop_assert!(owners(&a.org.members) >= 1);
            if !matches!(op, Op::Succeed) {
                for at in all_places() {
                    prop_assert!(rung_level(&a, &actor, &at) <= rung_level(&before, &actor, &at),
                        "{:?} raised itself at {:?} by {:?}", actor, at, op);
                }
            }
            for p in &people {
                for ks in keys_for(&a, p) {
                    prop_assert!(holds(&a, p, &ks.at));
                }
                // whoever reaches a thing through a grant gets keys for it
                for g in &a.grants {
                    if let Where::Thing(s, t) = g.at {
                        if holds(&a, p, &g.at) {
                            let set = keyset_of(&a, s, &t);
                            prop_assert!(keys_for(&a, p).iter().any(|k| k.at == set.at),
                                "{:?} reaches {:?} with no keys for it", p, g.at);
                        }
                    }
                }
                for set in &a.keys {
                    if holds(&before, p, &set.at) && !holds(&a, p, &set.at) {
                        prop_assert!(set.epoch >= before.next_epoch, "{:?} lost {:?} with no new epoch", p, set.at);
                    }
                    if let Some(was) = before.keys.iter().find(|k| k.at == set.at) {
                        prop_assert!(set.epoch >= was.epoch);
                    } else {
                        prop_assert!(set.epoch >= before.next_epoch);
                    }
                }
            }
            // epochs are never shared or reused, and sets never outnumber grants
            let mut es: Vec<u64> = a.keys.iter().map(|k| k.epoch).collect();
            es.sort();
            es.dedup();
            prop_assert_eq!(es.len(), a.keys.len());
            prop_assert!(a.keys.iter().all(|k| k.epoch < a.next_epoch && !matches!(k.at, Where::Everything)));
            prop_assert!(a.keys.len() <= SERVICES + a.grants.len());
            prop_assert!(level(Rung::Read) >= 1);
        }
    }
}

#[test]
fn grant_churn_uses_up_nothing_and_taking_back_always_goes_through() {
    let (o, f) = (key(1), key(6));
    let mut a = new_access(o, Kind::Personal, 0);
    let album = Where::Thing(Service::Photos, ALBUM);
    let mut last = 0;
    for i in 0..100_000u64 {
        // thirty seconds apart: the window resets each day
        let now = i * 30;
        act(&mut a, &o, &grant(Who::Person(f), Rung::Read, album), now, &[]).unwrap();
        let e = epoch(&a, album);
        assert!(e > last || i == 0);
        last = e;
        act(&mut a, &o, &Op::Ungrant(Who::Person(f), album), now, &[]).unwrap();
        assert!(!has_set(&a, album));
        assert_eq!(a.keys.len(), FOUNDED);
    }
    assert!(a.grants.is_empty());
    assert_eq!(a.made.len(), 1);
}

#[test]
fn a_day_of_new_sets_is_bounded_per_account() {
    use commonty_accounts_core::access::MAX_MADE;
    let o = key(1);
    let mut a = new_access(o, Kind::Personal, 0);
    let f = key(6);
    for i in 0..MAX_MADE {
        let mut t = [0u8; 32];
        t[..8].copy_from_slice(&i.to_be_bytes());
        act(&mut a, &o, &grant(Who::Person(f), Rung::Read, Where::Thing(Service::Files, t)), 0, &[]).unwrap();
    }
    let more = grant(Who::Person(f), Rung::Read, Where::Thing(Service::Files, [0xee; 32]));
    let before = format!("{a:?}");
    assert_eq!(act(&mut a, &o, &more, 0, &[]), Err(Refused::Full));
    // refused, it changed nothing
    assert_eq!(format!("{a:?}"), before);
    // taking back is never counted
    let g = a.grants[0];
    act(&mut a, &o, &Op::Ungrant(g.who, g.at), 0, &[]).unwrap();
    // a day later there is room again
    act(&mut a, &o, &more, 24 * 60 * 60, &[]).unwrap();
}

#[test]
fn a_thing_set_only_when_needed() {
    let (o, m, c) = (key(1), key(3), key(5));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(m, Role::Member)).unwrap();
    let repo = Where::Thing(Service::Git, REPO);
    // a member already reaches the repository through the service's keys
    run(&mut a, &o, grant(Who::Person(m), Rung::Manage, repo)).unwrap();
    assert_eq!(a.keys.len(), FOUNDED);
    // someone with all of Git does not need it either
    run(&mut a, &o, grant(Who::Person(c), Rung::Read, Where::Service(Service::Git))).unwrap();
    run(&mut a, &o, grant(Who::Person(c), Rung::Write, repo)).unwrap();
    assert_eq!(a.keys.len(), FOUNDED);
    // taking Git away leaves the repository grant: its own set comes, at a
    // fresh epoch, and the Git set moves on
    let git = epoch(&a, Where::Service(Service::Git));
    run(&mut a, &o, Op::Ungrant(Who::Person(c), Where::Service(Service::Git))).unwrap();
    assert!(epoch(&a, Where::Service(Service::Git)) > git);
    let ks = keys_for(&a, &c);
    assert_eq!(ks.len(), 1);
    assert_eq!(ks[0].at, repo);
    assert!(allows(&a, &c, &repo, Rung::Write));
}

// a record at its limits: a taking back still goes through, and in time
fn full_record() -> (Access, Key) {
    use commonty_accounts_core::access::{KeySet, Team, MAX_GRANTS, MAX_TEAM_PEOPLE};
    let o = key(1);
    let mut a = new_access(o, Kind::Work, 0);
    let people: Vec<Key> = (0..MAX_TEAM_PEOPLE as u32)
        .map(|i| {
            let mut k = [7u8; 32];
            k[..4].copy_from_slice(&i.to_be_bytes());
            k
        })
        .collect();
    a.teams.push(Team { id: 0, name: b"all".to_vec(), people: people.clone() });
    a.next_team = 1;
    for i in 0..MAX_GRANTS {
        let mut t = [9u8; 32];
        t[..8].copy_from_slice(&(i as u64).to_be_bytes());
        let at = Where::Thing(Service::Files, t);
        a.grants.push(Grant { who: Who::Team(0), rung: Rung::Write, at });
        a.keys.push(KeySet { at, epoch: a.next_epoch });
        a.next_epoch += 1;
    }
    (a, people[0])
}

// this thread's time on a CPU so far (Linux: the first field of its
// schedstat, in nanoseconds); None where it cannot be read
fn thread_cpu() -> Option<std::time::Duration> {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    Some(std::time::Duration::from_nanos(text.split_whitespace().next()?.parse().ok()?))
}

#[test]
fn taking_back_never_runs_out_of_room_and_stays_quick() {
    let (a, p) = full_record();
    let o = key(1);
    // the Worker allows 30 s of CPU a request; each of the worst changes,
    // one request each, takes far less of this thread's CPU (on Linux; the
    // wall clock elsewhere), whatever else the machine runs beside it
    let timed = |x: &mut Access, op: Op| {
        let (cpu, wall) = (thread_cpu(), std::time::Instant::now());
        run(x, &o, op).unwrap();
        let took = match (cpu, thread_cpu()) {
            (Some(a), Some(b)) => b.saturating_sub(a),
            _ => wall.elapsed(),
        };
        assert!(took.as_secs() < 10, "a worst change took {took:?} of this thread's CPU");
    };
    let mut x = a.clone();
    timed(&mut x, Op::Part(0, p));
    assert!(keys_for(&x, &p).is_empty());
    let mut y = a.clone();
    timed(&mut y, Op::DropTeam(0));
    assert!(keys_for(&y, &p).is_empty());
    assert_eq!(y.keys.len(), FOUNDED);
    let mut z = a.clone();
    let g = z.grants[0];
    timed(&mut z, Op::Ungrant(g.who, g.at));
    assert_eq!(z.keys.len(), a.keys.len() - 1);
    // removing someone from a full record: their reach worked out once
    // before and once after
    let mut r = a.clone();
    timed(&mut r, Op::Remove(p));
    assert!(keys_for(&r, &p).is_empty());
    assert!(!r.teams[0].people.contains(&p));
    // making is what runs out, never taking back
    let mut w = a;
    assert_eq!(
        run(&mut w, &o, grant(Who::Person(key(3)), Rung::Read, Where::Thing(Service::Git, REPO))),
        Err(Refused::Full)
    );
}

#[test]
fn a_take_back_is_counted_but_never_refused() {
    use commonty_accounts_core::access::{Made, MAX_MADE, MAX_MADE_ALL};
    for whole_record in [false, true] {
        let (o, c) = (key(1), key(5));
        let mut a = new_access(o, Kind::Work, 0);
        let repo = Where::Thing(Service::Git, REPO);
        run(&mut a, &o, grant(Who::Person(c), Rung::Read, Where::Service(Service::Git))).unwrap();
        run(&mut a, &o, grant(Who::Person(c), Rung::Write, repo)).unwrap();
        if whole_record {
            a.made_all = Made { by: [0; 32], since: 0, sets: MAX_MADE_ALL };
        } else {
            a.made = vec![Made { by: o, since: 0, sets: MAX_MADE }];
        }
        // the take-back needs the repository's own set: made, counted, not refused
        run(&mut a, &o, Op::Ungrant(Who::Person(c), Where::Service(Service::Git))).unwrap();
        assert!(has_set(&a, repo));
        // the next grant that needs a set waits for the window
        let album = Where::Thing(Service::Photos, ALBUM);
        assert_eq!(run(&mut a, &o, grant(Who::Person(c), Rung::Read, album)), Err(Refused::Full));
        act(&mut a, &o, &grant(Who::Person(c), Rung::Read, album), 24 * 60 * 60, &[]).unwrap();
    }
}

#[test]
fn take_backs_never_fill_the_records_window() {
    use commonty_accounts_core::access::{Made, MAX_MADE_ALL};
    let (o, c, ad) = (key(1), key(5), key(2));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(ad, Role::Admin)).unwrap();
    let repo = Where::Thing(Service::Git, REPO);
    run(&mut a, &o, grant(Who::Person(c), Rung::Read, Where::Service(Service::Git))).unwrap();
    run(&mut a, &o, grant(Who::Person(c), Rung::Write, repo)).unwrap();
    a.made_all = Made { by: [0; 32], since: 0, sets: MAX_MADE_ALL - 1 };
    // the admin's take-back makes the repository's set: counted for the admin only
    run(&mut a, &ad, Op::Ungrant(Who::Person(c), Where::Service(Service::Git))).unwrap();
    assert_eq!(a.made_all.sets, MAX_MADE_ALL - 1);
    // so the owner may still grant
    run(&mut a, &o, grant(Who::Person(c), Rung::Read, Where::Thing(Service::Photos, ALBUM))).unwrap();
}

#[test]
fn an_admin_never_widens_who_removes() {
    use commonty_accounts_core::org::{family, Removers};
    let (o, ad) = (key(1), key(2));
    let mut a = new_access(o, Kind::Family, 0);
    run(&mut a, &o, Op::Add(ad, Role::Admin)).unwrap();
    let mut wider = family();
    wider.removers = Removers::OwnersAndAdmins;
    assert_eq!(run(&mut a, &ad, Op::Configure(wider)), Err(Refused::NotAllowed));
    // other settings stay an admin's
    let mut storage = family();
    storage.storage = commonty_accounts_core::org::StorageMode::Owners;
    run(&mut a, &ad, Op::Configure(storage)).unwrap();
    run(&mut a, &o, Op::Configure(wider)).unwrap();
}

#[test]
fn only_who_manages_the_organisation_hides_its_apps() {
    use commonty_accounts_core::org::{work, StorageMode};
    let (o, ad, m, w, c) = (key(1), key(2), key(3), key(4), key(5));
    let mut a = new_access(o, Kind::Work, 0);
    run(&mut a, &o, Op::Add(ad, Role::Admin)).unwrap();
    run(&mut a, &o, Op::Add(m, Role::Member)).unwrap();
    // write on everything by a grant, and write on one service: neither manages it
    run(&mut a, &o, grant(Who::Person(w), Rung::Write, Where::Everything)).unwrap();
    run(&mut a, &o, grant(Who::Person(c), Rung::Write, Where::Service(Service::Files))).unwrap();
    for writer in [m, w, c] {
        assert!(run(&mut a, &writer, Op::Hide(0b100)).is_err(), "a writer hides nothing");
    }
    assert_eq!(a.org.settings.hidden, 0);
    run(&mut a, &ad, Op::Hide(0b100)).unwrap();
    assert_eq!(a.org.settings.hidden, 0b100);
    run(&mut a, &o, Op::Hide(0b101)).unwrap();
    assert_eq!(a.org.settings.hidden, 0b101);
    // the other settings never change what is hidden
    let mut storage = work();
    storage.storage = StorageMode::Shared;
    storage.hidden = 0;
    run(&mut a, &ad, Op::Configure(storage)).unwrap();
    assert_eq!((a.org.settings.storage, a.org.settings.hidden), (StorageMode::Shared, 0b101));
    assert!(run(&mut a, &m, Op::Configure(storage)).is_err());
    assert_eq!(a.org.settings.hidden, 0b101);
}

#[test]
fn movies_keys_come_by_open() {
    let (o, m, g) = (key(1), key(3), key(4));
    let mut a = new_access(o, Kind::Family, 0);
    run(&mut a, &o, Op::Add(m, Role::Member)).unwrap();
    run(&mut a, &o, Op::Add(g, Role::Guest)).unwrap();
    let movies = Where::Service(Service::Movies);
    // a record folds as it did before Movies: three sets, the counter at three
    assert!(!has_set(&a, movies));
    assert_eq!(a.next_epoch, 3);
    // a guest reads only: it cannot open; a member writes: it can, once
    assert_eq!(run(&mut a, &g, Op::Open(Service::Movies)), Err(Refused::NotAllowed));
    run(&mut a, &m, Op::Open(Service::Movies)).unwrap();
    assert_eq!(epoch(&a, movies), 3);
    assert_eq!(a.next_epoch, 4);
    assert_eq!(run(&mut a, &o, Op::Open(Service::Movies)), Err(Refused::Opened));
    assert_eq!(run(&mut a, &o, Op::Open(Service::Files)), Err(Refused::Opened));
    // everyone in the family holds it, the guest too; the section is shown
    for k in [o, m, g] {
        assert!(holds(&a, &k, &movies));
        assert!(keys_for(&a, &k).iter().any(|s| s.at == movies && s.epoch == 3));
    }
    assert!(sections(&a, &m).contains(&Service::Movies));
    let lib = Where::Thing(Service::Movies, ALBUM);
    assert_eq!(keyset_of(&a, Service::Movies, &ALBUM).epoch, 3);
    assert!(allows(&a, &m, &lib, Rung::Write));
    assert!(!allows(&a, &g, &lib, Rung::Write));
    // someone removed: the Movies set moves to an epoch they never had
    run(&mut a, &o, Op::Remove(m)).unwrap();
    assert!(epoch(&a, movies) > 3);
    assert!(!holds(&a, &m, &movies));
    // a grant on Movies alone reaches Movies and nothing else
    let c = key(6);
    run(&mut a, &o, grant(Who::Person(c), Rung::Read, movies)).unwrap();
    assert_eq!(sections(&a, &c), vec![Service::Movies]);
    assert!(!allows(&a, &c, &Where::Service(Service::Photos), Rung::Read));
}

// A kind this version has no name for is folded like Movies, change by change:
// the same key sets at the same epochs, or every key after it would be another
// one here than where the kind is known. Its section is not shown.
#[test]
fn a_kind_from_later_folds_like_one_known_and_is_not_shown() {
    let (o, m, c) = (key(1), key(3), key(6));
    let fold = |s: Service| {
        let mut a = new_access(o, Kind::Family, 0);
        let thing = Where::Thing(s, ALBUM);
        for (who, op) in [
            (o, Op::Add(m, Role::Member)),
            (m, Op::Open(s)),
            (o, grant(Who::Person(c), Rung::Read, thing)),
            (o, grant(Who::Person(c), Rung::Read, Where::Service(Service::Files))),
            (o, Op::Remove(m)),
            (o, Op::Ungrant(Who::Person(c), thing)),
            (o, grant(Who::Person(m), Rung::Write, Where::Service(Service::Git))),
        ] {
            run(&mut a, &who, op).unwrap();
        }
        a
    };
    let (known, later) = (fold(Service::Movies), fold(Service::Later(9)));
    assert_eq!(known.next_epoch, later.next_epoch);
    assert_eq!(known.keys.iter().map(|k| k.epoch).collect::<Vec<_>>(), later.keys.iter().map(|k| k.epoch).collect::<Vec<_>>());
    for s in [Service::Files, Service::Git, Service::Photos] {
        assert_eq!(epoch(&known, Where::Service(s)), epoch(&later, Where::Service(s)));
    }
    assert_eq!(epoch(&known, Where::Service(Service::Movies)), epoch(&later, Where::Service(Service::Later(9))));
    // two kinds are never one: a grant in one says nothing of the other
    let mut two = later.clone();
    run(&mut two, &o, grant(Who::Person(c), Rung::Read, Where::Service(Service::Later(9)))).unwrap();
    assert!(allows(&two, &c, &Where::Thing(Service::Later(9), ALBUM), Rung::Read));
    assert!(!allows(&two, &c, &Where::Thing(Service::Later(10), ALBUM), Rung::Read));
    assert_eq!(sections(&later, &o), vec![Service::Files, Service::Git, Service::Photos, Service::Movies]);
}

// Changes over many key sets look reach up from `reach_of`: it says at
// every place what `rung_level` says.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn a_reach_worked_out_once_says_what_is_asked_one_place_at_a_time(
        grants in prop::collection::vec((0usize..4, 0u8..4, 0u8..4, any::<bool>(), 0usize..3), 1..40)
    ) {
        use commonty_accounts_core::access::{reach_level, reach_of};
        let services = [Service::Files, Service::Movies, Service::Later(4), Service::Later(15)];
        let rungs = [Rung::Read, Rung::Comment, Rung::Write];
        let id = |first: u8, last: u8| {
            let mut t = [7; 32];
            t[0] = first;
            t[31] = last;
            t
        };
        let (o, m) = (key(1), key(5));
        let mut a = new_access(o, Kind::Work, 0);
        run(&mut a, &o, Op::AddTeam(b"t".to_vec())).unwrap();
        run(&mut a, &o, Op::Add(m, Role::Guest)).unwrap();
        run(&mut a, &o, Op::Join(0, m)).unwrap();
        for &(s, first, last, team, r) in &grants {
            let who = if team { Who::Team(0) } else { Who::Person(m) };
            run(&mut a, &o, grant(who, rungs[r], Where::Thing(services[s], id(first, last)))).unwrap();
        }
        let reach = reach_of(&a, &m);
        for service in services {
            prop_assert_eq!(reach_level(&reach, &Where::Service(service)), rung_level(&a, &m, &Where::Service(service)));
            for first in 0..4 {
                for last in 0..4 {
                    let at = Where::Thing(service, id(first, last));
                    prop_assert_eq!(reach_level(&reach, &at), rung_level(&a, &m, &at), "{:?}", at);
                }
            }
        }
    }
}

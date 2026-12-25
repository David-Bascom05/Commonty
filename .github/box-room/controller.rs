// The live controller's own code with what the released and the new boxes'
// signed releases say of themselves (capabilities.json, from both trees'
// settings for boxes of 8, 16 and 33 GB). Added to its tests/scheduling.rs
fn says(release: &str, size: &str) -> Vec<String> {
    let all: serde_json::Value = serde_json::from_str(include_str!("capabilities.json")).unwrap();
    serde_json::from_value(all[release][size].clone()).unwrap()
}

#[test]
fn what_the_new_release_says_is_taken_as_it_is() {
    for release in ["old", "new"] {
        for size in ["b8", "b16", "b32"] {
            assert!(capabilities_valid(&says(release, size)), "{release} {size}");
        }
    }
    let room = |release: &str, size: &str| commonty_control_worker::compute::room_of(&says(release, size)).map(|r| (r.cpu_millis, r.memory >> 20));
    assert_eq!((room("old", "b16"), room("new", "b16")), (Some((2000, 3584)), Some((16000, 10240))));
    assert_eq!((room("old", "b32"), room("new", "b32")), (Some((6000, 7680)), Some((48000, 26624))));
    assert_eq!((room("old", "b8"), room("new", "b8")), (None, None));
}

#[test]
fn boxes_change_one_by_one_and_every_computer_and_job_stays_placed() {
    use commonty_control_worker::compute::{Ask, Candidate};
    const GIB: u64 = 1 << 30;
    let owner = [1u8; 32];
    let sizes = [(1u64, "b16"), (2, "b32"), (3, "b8")];
    let seen = |e: &Engine| -> Vec<Candidate> {
        e.state.nodes.values().map(|n| Candidate {
            id: n.id,
            key: n.key.clone(),
            name: n.name.clone(),
            active: true,
            ours: true,
            genuine: true,
            capabilities: n.capabilities.clone(),
            kvm: true,
            images: vec!["nixos".into()],
            jobs: e.state.jobs_beside_computers(n.id),
        }).collect()
    };
    let ask = |n: u8, cpu_millis: u64, memory: u64| Ask {
        id: format!("{n:016x}"),
        name: format!("dev{n}"),
        os: "nixos".into(),
        image: None,
        cpu_millis,
        memory,
        root_bytes: 8 * GIB,
        home_bytes: GIB,
        place: "any".into(),
        user: "dana".into(),
        ssh_keys: vec![format!("ssh-ed25519 {}", "A".repeat(68))],
    };
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let (mut e, c) = setup();
        let policy = Default::default();
        for (id, size) in sizes {
            e.state.nodes.get_mut(&id).unwrap().capabilities = says("old", size);
        }
        // each of the two that host has a computer that takes most of the released room
        for (n, cpu, memory, on) in [(1, 6000, 7 * GIB, 2), (2, 2000, 3 * GIB, 1)] {
            let ask = ask(n, cpu, memory);
            let boxes = seen(&e);
            let chosen = e.compute.choose(&hex::encode(owner), &ask, &boxes, &policy).unwrap().clone();
            assert_eq!(chosen.id, on);
            e.compute.create(&owner, "David", &ask, &chosen, 100).unwrap();
        }
        let five = ask(9, 4000, 5 * GIB);
        assert!(e.compute.choose(&hex::encode(owner), &five, &seen(&e), &policy).is_err(), "no released box has that room left");
        submit(&mut e, &c, 60, 100);
        e.reconcile(100).unwrap();
        assert!(job_box(&e, 60).is_some());
        let was: Vec<_> = e.compute.kept.iter().map(|(id, k)| (id.clone(), k.box_id)).collect();
        let mut changed = Vec::new();
        for (step, at) in order.into_iter().enumerate() {
            let (id, size) = sizes[at];
            let node = e.state.nodes.get_mut(&id).unwrap();
            node.capabilities = says("new", size);
            node.release = hash(10);
            node.release_counter = 2;
            changed.push(id);
            let job = 61 + step as u8;
            submit(&mut e, &c, job, 100);
            e.reconcile(100).unwrap();
            let now: Vec<_> = e.compute.kept.iter().filter(|(_, k)| k.running).map(|(id, k)| (id.clone(), k.box_id)).collect();
            assert_eq!(now, was, "every computer still runs where it was");
            for j in 60..=job {
                assert!(job_box(&e, j).is_some(), "job {j} is placed after {changed:?}: {}", e.state.jobs[&hash(j)].queued_reason);
            }
            // a computer no released box has room for goes to a new one that has
            let boxes = seen(&e);
            match e.compute.choose(&hex::encode(owner), &five, &boxes, &policy) {
                Ok(b) => assert!(b.id != 3 && changed.contains(&b.id), "{} after {changed:?}", b.id),
                Err(why) => assert_eq!(changed, [3], "{why}"),
            }
        }
        // a new box's room is used up by computers and jobs together, and not one more
        let (id, _) = sizes[0];
        let boxes = seen(&e);
        let on = boxes.iter().find(|b| b.id == id).unwrap().clone();
        let left = 10 * GIB - (3 * GIB + 256 * (1 << 20)) - on.jobs.memory;
        let only = [on.clone()];
        let too_much = ask(10, 4000, left - 128 * (1 << 20));
        assert!(e.compute.choose(&hex::encode(owner), &too_much, &only, &policy).is_err());
        let fits = ask(11, 4000, (left >> 20 << 20) - 512 * (1 << 20));
        assert_eq!(e.compute.choose(&hex::encode(owner), &fits, &only, &policy).unwrap().id, id);
    }
}

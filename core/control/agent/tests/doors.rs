//! A box as a door for members' sites: which tunnels it is connected to
use commonty_control_agent::doors::{have, resume, settle, unit};
use commonty_control_worker::doors::Answer;
use std::os::unix::fs::PermissionsExt;

fn answer(tunnels: &[(u64, Option<&str>)]) -> Answer {
    Answer { tunnels: tunnels.iter().map(|(n, k)| (*n, k.map(str::to_string))).collect() }
}

#[test]
fn a_door_is_on_the_next_tunnel_before_it_leaves_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let keys = dir.path().join("sites-doors");
    let mut ran = Vec::new();
    let mut go = |a: &Answer, fail: &str| {
        ran.clear();
        let wrong = settle(&keys, a, &mut |verb, unit| {
            ran.push(format!("{verb} {unit}"));
            if verb == fail { Err(format!("{unit} did not {verb}")) } else { Ok(()) }
        });
        (ran.clone(), wrong.len())
    };
    assert_eq!(go(&answer(&[]), ""), (vec![], 0));
    assert_eq!(go(&answer(&[(1, Some("one"))]), "").0, [format!("start {}", unit(1))]);
    let file = keys.join("1");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    // both during a change, then the next alone
    go(&answer(&[(1, None), (2, Some("two"))]), "");
    assert_eq!(have(&keys).unwrap(), [1, 2].into());
    // one that does not stop is tried again: its key is still there
    assert_eq!(go(&answer(&[(2, None)]), "stop").1, 1);
    assert_eq!(have(&keys).unwrap(), [1, 2].into());
    assert_eq!(go(&answer(&[(2, None)]), "").0, [format!("start {}", unit(2)), format!("stop {}", unit(1))]);
    assert_eq!(have(&keys).unwrap(), [2].into());
    // a key that does not read is not kept and stops nothing else; one it
    // was not given starts nothing
    let (did, wrong) = go(&answer(&[(2, None), (3, Some("a b\n")), (4, None)]), "");
    assert_eq!((did, wrong), (vec![format!("start {}", unit(2))], 1));
    assert_eq!(have(&keys).unwrap(), [2].into());
    // the box starts again: on the tunnel at once, with no controller
    let mut ran = Vec::new();
    assert!(resume(&keys, &mut |v, u| { ran.push(format!("{v} {u}")); Ok(()) }).is_empty());
    assert_eq!(ran, [format!("start {}", unit(2))]);
    // no longer a door
    go(&answer(&[]), "");
    assert!(have(&keys).unwrap().is_empty());
}

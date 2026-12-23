use commonty_git_core::queue::*;

fn oid(n: u8) -> Vec<u8> {
    vec![n; 20]
}

const BASE: u8 = 1;

fn entry(number: u64, head: u8, since: u64) -> Entry {
    Entry { number, head: oid(head), now: oid(head), since, draft: false }
}

fn made(number: u64, commit: u8, on: u8, head: u8, tested: Tested) -> Candidate {
    Candidate { number, commit: oid(commit), on: oid(on), head: oid(head), made: 100, tested }
}

fn ejected(steps: &[Step]) -> Vec<u64> {
    steps.iter().filter_map(|s| if let Step::Eject { number, .. } = s { Some(*number) } else { None }).collect()
}

fn merges(steps: &[Step]) -> Vec<Vec<u8>> {
    steps.iter().filter_map(|s| if let Step::Merge { commit, .. } = s { Some(commit.clone()) } else { None }).collect()
}

#[test]
fn one_at_a_time_in_the_order_queued() {
    let q = [entry(8, 8, 20), entry(9, 9, 10)];
    assert_eq!(plan(&oid(BASE), &q, &[], 1), vec![Step::Build { number: 9, on: oid(BASE), head: oid(9) }]);
}

#[test]
fn only_the_tested_commit_is_merged() {
    let q = [entry(7, 7, 10)];
    let c = [made(7, 50, BASE, 7, Tested::Pending)];
    assert_eq!(plan(&oid(BASE), &q, &c, 1), vec![]);
    let c = [made(7, 50, BASE, 7, Tested::Passed)];
    assert_eq!(plan(&oid(BASE), &q, &c, 1), vec![Step::Merge { number: 7, commit: oid(50) }]);
    // the base moved under it: what passed is no longer what would land
    assert_eq!(plan(&oid(2), &q, &c, 1), vec![Step::Build { number: 7, on: oid(2), head: oid(7) }]);
}

#[test]
fn a_push_takes_it_out() {
    let mut e = entry(7, 7, 10);
    e.now = oid(8);
    let c = [made(7, 50, BASE, 7, Tested::Passed)];
    let steps = plan(&oid(BASE), &[e.clone()], &c, 1);
    assert_eq!(ejected(&steps), vec![7]);
    assert!(merges(&steps).is_empty());
    assert!(steps.contains(&Step::Drop { number: 7 }));
    e.now = vec![];
    assert_eq!(ejected(&plan(&oid(BASE), &[e.clone()], &[], 1)), vec![7]);
    e.now = oid(7);
    e.draft = true;
    assert_eq!(ejected(&plan(&oid(BASE), &[e], &c, 1)), vec![7]);
}

#[test]
fn a_failure_takes_the_front_out_and_nothing_merges_with_it() {
    let q = [entry(7, 7, 10), entry(8, 8, 20)];
    let c = [made(7, 50, BASE, 7, Tested::Failed("the check \"test\" failed".into())), made(8, 60, 50, 8, Tested::Passed)];
    let steps = plan(&oid(BASE), &q, &c, 2);
    assert_eq!(ejected(&steps), vec![7]);
    assert!(merges(&steps).is_empty());
    // the one behind holds the failed change: its candidate goes
    assert!(steps.contains(&Step::Drop { number: 8 }));
}

// no result is not a failure: a runner that never came leaves it waiting
#[test]
fn no_result_waits() {
    let q = [entry(7, 7, 10)];
    let c = [made(7, 50, BASE, 7, Tested::Pending)];
    assert_eq!(plan(&oid(BASE), &q, &c, 1), vec![]);
}

#[test]
fn a_depth_tests_each_on_the_one_ahead() {
    let q = [entry(7, 7, 10), entry(8, 8, 20), entry(9, 9, 30)];
    let c = [made(7, 50, BASE, 7, Tested::Pending)];
    assert_eq!(plan(&oid(BASE), &q, &c, 2), vec![Step::Build { number: 8, on: oid(50), head: oid(8) }]);
    // further back a failure waits its turn; the third is past the depth
    let c = [made(7, 50, BASE, 7, Tested::Pending), made(8, 60, 50, 8, Tested::Failed("x".into()))];
    assert_eq!(plan(&oid(BASE), &q, &c, 2), vec![]);
    // once the front merged, the base is its candidate and the next one holds
    let c = [made(8, 60, 50, 8, Tested::Passed)];
    assert_eq!(plan(&oid(50), &q[1..], &c, 1), vec![Step::Merge { number: 8, commit: oid(60) }]);
}

#[test]
fn queued_again_is_tested_again() {
    let q = [entry(7, 7, 101)];
    let c = [made(7, 50, BASE, 7, Tested::Failed("x".into()))];
    assert_eq!(plan(&oid(BASE), &q, &c, 1), vec![Step::Build { number: 7, on: oid(BASE), head: oid(7) }]);
}

#[test]
fn branches_of_what_left_the_queue_go() {
    let c = [made(7, 50, BASE, 7, Tested::Pending)];
    assert_eq!(plan(&oid(BASE), &[], &c, 1), vec![Step::Drop { number: 7 }]);
}

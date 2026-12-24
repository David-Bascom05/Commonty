//! What a team's change log promises (src/testing.rs), of the one in memory;
//! app/projects asks the same of the one on core's saves
use commonty_projects::store::{Log, MemoryLog};
use commonty_projects::testing;

fn open() -> Box<dyn Log> {
    Box::new(MemoryLog::default())
}

#[test]
fn a_change_is_kept_once_and_found_by_its_stamp() {
    testing::a_change_is_kept_once_and_found_by_its_stamp(open(), 7);
}

#[test]
fn changes_come_back_in_the_order_they_were_taken() {
    testing::changes_come_back_in_the_order_they_were_taken(open(), 1);
}

#[test]
fn two_changes_under_one_stamp_leave_the_same_one_in_any_order() {
    testing::two_changes_under_one_stamp_leave_the_same_one_in_any_order(open);
}

//! Failures the simulator found, each cut down to its shortest script and
//! kept by name. All are in the Files drive as it stands on files-drive (the
//! stage, its space store, or the client's calls made for it), none of which
//! a release has. A test of a standing bug (`still`) says the failure shows;
//! when a fix lands it fails, and becomes the story passing (`mended`).
use commonty_storage_sim::script::Trouble::{Down, Lost};
use commonty_drive::store::{Spot, StageId};
use commonty_sim::run_script;
use commonty_storage_sim::content::Content;
use commonty_storage_sim::real::Real;
use commonty_storage_sim::remote::Files;
use std::collections::HashMap;
use commonty_storage_sim::script::{Step, Step::*};
use commonty_storage_sim::{Kind, Shape, Storage};

const DOWN: bool = false;
const SPACE: bool = true;

fn save(name: u32, space: bool) -> Step {
    Save { dev: 0, name, space }
}
fn rename(file: u32, name: u32, space: bool) -> Step {
    Rename { dev: 0, file, name, space }
}
fn settle(secs: u8) -> Step {
    Settle { dev: 0, secs }
}

fn mended(seed: u64, devices: u8, names: u32, dirs: u32, steps: Vec<Step>) {
    replay(None, seed, devices, names, dirs, steps);
}

fn still(kind: Kind, seed: u64, devices: u8, names: u32, dirs: u32, steps: Vec<Step>) {
    replay(Some(kind), seed, devices, names, dirs, steps);
}

fn replay(kind: Option<Kind>, seed: u64, devices: u8, names: u32, dirs: u32, steps: Vec<Step>) {
    let model = Storage { shape: Some(Shape { devices, names, dirs }), ..Default::default() };
    let o = run_script(&model, seed, &steps, true);
    assert_eq!(o.kind(), kind, "no longer as expected (a fixed bug becomes `mended`)\n{}", o.story.join("\n"));
}

#[test]
fn a_folder_renamed_onto_a_name_another_folder_left_waits_for_ever() {
    still(Kind::Stuck, 5, 1, 2, 2, vec![
        MakeDir { dev: 0, dir: 3019325795, space: DOWN },
        save(1646718428, DOWN),
        save(2565667470, DOWN),
        RenameDir { dev: 0, dir: 4043750801, to: 4080783164 },
        MakeDir { dev: 0, dir: 3441003639, space: DOWN },
        settle(3),
        DeleteDir { dev: 0, dir: 3430548251 },
        rename(3988034346, 3879290901, DOWN),
        RenameDir { dev: 0, dir: 653962677, to: 3479467180 },
    ]);
}

#[test]
fn a_file_made_where_another_was_renamed_away_is_dropped_while_open() {
    mended(1493, 1, 5, 1, vec![
        save(970084484, DOWN),
        rename(2566613415, 1088698656, DOWN),
        settle(3),
        rename(2876628370, 1043020360, DOWN),
        save(3722562476, DOWN),
        Open { dev: 0, file: 1545977043 },
        settle(61),
    ]);
}

#[test]
fn a_save_is_dropped_when_its_rename_lands_and_the_next_call_fails() {
    mended(40, 1, 2, 3, vec![
        MakeDir { dev: 0, dir: 1513262993, space: DOWN },
        save(2279045279, DOWN),
        rename(1047999859, 1938893643, DOWN),
        settle(61),
        Trouble { dev: 0, what: Down(2) },
        rename(1040080629, 4276147654, DOWN),
        save(1694507311, DOWN),
        save(878994692, DOWN),
        save(3569032352, DOWN),
        settle(61),
        Sync { dev: 0 },
    ]);
}

#[test]
fn a_file_moved_over_another_into_a_space_leaves_the_old_one_under_the_name() {
    still(Kind::Differs, 7, 1, 4, 3, vec![save(2549900414, DOWN), save(2322810051, DOWN), save(3356810041, SPACE), settle(31), rename(1063529083, 1117931105, SPACE)]);
}

#[test]
fn names_swapped_in_one_commit_end_under_the_wrong_names() {
    still(Kind::Differs, 848, 1, 2, 2, vec![
        MakeDir { dev: 0, dir: 420192229, space: DOWN },
        save(3484527196, DOWN),
        save(1240747541, DOWN),
        save(2286885235, DOWN),
        save(330970882, DOWN),
        settle(61),
        rename(3056685928, 3294090524, DOWN),
        rename(1510561379, 2562188360, DOWN),
        rename(3884134586, 1075722605, DOWN),
    ]);
}

#[test]
fn a_new_file_replaces_unseen_one_another_device_made_first() {
    still(Kind::Unseen, 1, 2, 5, 1, vec![
        Save { dev: 1, name: 1846518363, space: DOWN },
        save(580365073, DOWN),
        Sync { dev: 0 },
        save(3265098352, DOWN),
        settle(61),
        Sync { dev: 1 },
    ]);
}

#[test]
fn a_save_after_a_move_out_of_a_space_lands_beside_the_file_as_a_conflict() {
    still(Kind::Differs, 169, 1, 2, 1, vec![
        save(1440047809, DOWN),
        rename(1145581918, 4150610922, SPACE),
        save(2826034350, DOWN),
        settle(3),
        Delete { dev: 0, file: 1474912278 },
        rename(4138703113, 2573585887, DOWN),
        save(1260441105, DOWN),
        settle(61),
        Delete { dev: 0, file: 2773835581 },
    ]);
}

#[test]
fn a_space_rename_whose_answer_is_lost_is_tried_for_ever() {
    still(Kind::Stuck, 490, 1, 5, 3, vec![save(1983591825, SPACE), settle(61), rename(3527458451, 1065880878, SPACE), Trouble { dev: 0, what: Lost(0) }, settle(61)]);
}

#[test]
fn putting_back_a_mass_deletion_restores_an_old_deletion_over_a_newer_file() {
    // D/m11.dat deleted, then made anew; over 200 files deleted within five
    // minutes and put back: the old m11 is restored over the new one
    still(Kind::Differs, 19, 1, 2, 1, vec![
        Answer { dev: 0, delete: false },
        Bulk { dev: 0, dir: 709542327, count: 46 },
        settle(61),
        Delete { dev: 0, file: 1616957825 },
        settle(61),
        Bulk { dev: 0, dir: 766486260, count: 318 },
        settle(3),
        DeleteDir { dev: 0, dir: 490129430 },
    ]);
}

#[test]
fn a_rename_over_a_file_leaves_the_old_name_in_trash() {
    // Client::deleted says a rename's old name is not in Trash. Renamed
    // over another file it is, though its content lives on under the new one
    let mut own = Real::new();
    let (a, b) = (Content { id: 1, len: 20 }, Content { id: 2, len: 20 });
    let staged = HashMap::from([(StageId(1), a), (StageId(2), b)]);
    own.with_store(&staged, &mut |s| {
        s.put_on(&Spot::own("a.txt"), StageId(1), None).unwrap();
        let over = s.put_on(&Spot::own("b.txt"), StageId(2), None).unwrap();
        s.rename(&Spot::own("a.txt"), &Spot::own("b.txt"), Some(over)).unwrap();
    });
    assert_eq!(own.read("b.txt"), Some(a));
    let trash: Vec<_> = own.trash().into_iter().map(|(name, _, c)| (name, c)).collect();
    assert_eq!(trash, [("a.txt".to_string(), a)], "no longer as found: it should be empty");
}

#[test]
fn a_move_into_a_space_no_longer_writable_still_deletes_the_file() {
    // removed from the space without the device knowing yet: the copy into
    // it is refused, and the deletion of the person's own file commits
    // anyway, leaving it in Trash only
    still(Kind::Unseen, 821, 1, 4, 3, vec![
        save(1715079343, DOWN),
        settle(31),
        Share { dev: 0, rung: 0 },
        rename(3472351980, 4274268364, SPACE),
        settle(61),
    ]);
}

#[test]
fn a_refused_save_moved_out_of_its_space_leaves_the_old_name_waiting_for_ever() {
    still(Kind::Stuck, 21, 1, 4, 1, vec![
        Share { dev: 0, rung: 0 },
        save(2564054510, SPACE),
        settle(61),
        Sync { dev: 0 },
        rename(1177959943, 3050270489, DOWN),
    ]);
}

#[test]
fn a_clock_set_back_makes_trash_offer_the_older_deletion() {
    // deleted, saved anew, deleted again: with the clock behind, the first
    // deletion still counts as the newest, and what was just deleted is in
    // history only
    let mut own = Real::new();
    let (a, b) = (Content { id: 1, len: 20 }, Content { id: 2, len: 20 });
    let staged = HashMap::from([(StageId(1), a), (StageId(2), b)]);
    let at = Spot::own("b.txt");
    for (time, stage) in [(5000, 1), (1000, 2)] {
        own.set_time(time);
        own.with_store(&staged, &mut |s| {
            s.put_on(&at, StageId(stage), None).unwrap();
            s.delete(&at, false).unwrap();
        });
    }
    let trash: Vec<_> = own.trash().into_iter().map(|(name, _, c)| (name, c)).collect();
    assert_eq!(trash, [("b.txt".to_string(), a)], "no longer as found: it should offer the second content");
}

#[test]
fn a_deletion_removes_a_newer_save_its_person_never_saw() {
    // one device deletes while another's new save syncs in; the call goes by
    // name, and the version the deletion was made on (Op::Delete's base) is
    // not passed to the store
    let settle = |dev| Settle { dev, secs: 61 };
    still(Kind::Unseen, 1, 2, 2, 1, vec![
        save(0, DOWN),
        settle(0),
        Sync { dev: 0 },
        Sync { dev: 1 },
        Delete { dev: 1, file: 0 },
        save(0, DOWN),
        settle(0),
        Sync { dev: 0 },
        Sync { dev: 1 },
        settle(1),
    ]);
}

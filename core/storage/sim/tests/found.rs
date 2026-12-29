//! Failures the simulator found in the Files drive, each cut down to its
//! shortest script and kept by name. None was ever in a release. Each
//! failed on the stage and stores it was found in; all must pass.
use commonty_storage_sim::script::Trouble::{Down, Lost};
use commonty_sim::{run_script, run_seed};
use commonty_storage_sim::script::{Step, Step::*};
use commonty_storage_sim::{Config, Shape, Storage};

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

fn passes(seed: u64, devices: u8, names: u32, dirs: u32, steps: Vec<Step>) {
    let model = Storage { shape: Some(Shape { devices, names, dirs }), ..Default::default() };
    let o = run_script(&model, seed, &steps, true);
    assert_eq!(o.kind(), None, "{:?}\n{}", o.failure, o.story.join("\n"));
}

#[test]
fn a_folder_renamed_onto_a_name_another_folder_left_commits() {
    passes(5, 1, 2, 2, vec![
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
fn a_file_made_where_another_was_renamed_away_is_kept_while_open() {
    passes(1493, 1, 5, 1, vec![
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
fn a_save_is_kept_when_its_rename_lands_and_the_next_call_fails() {
    passes(40, 1, 2, 3, vec![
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
fn a_file_moved_over_another_into_a_space_replaces_it() {
    passes(7, 1, 4, 3, vec![save(2549900414, DOWN), save(2322810051, DOWN), save(3356810041, SPACE), settle(31), rename(1063529083, 1117931105, SPACE)]);
}

#[test]
fn names_swapped_in_one_commit_end_as_swapped() {
    passes(848, 1, 2, 2, vec![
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
fn a_new_file_goes_beside_one_another_device_made_first() {
    passes(1, 2, 5, 1, vec![
        Save { dev: 1, name: 1846518363, space: DOWN },
        save(580365073, DOWN),
        Sync { dev: 0 },
        save(3265098352, DOWN),
        settle(61),
        Sync { dev: 1 },
    ]);
}

#[test]
fn a_save_after_a_move_out_of_a_space_goes_on_the_file() {
    passes(169, 1, 2, 1, vec![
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
fn a_space_rename_whose_answer_is_lost_settles() {
    passes(490, 1, 5, 3, vec![save(1983591825, SPACE), settle(61), rename(3527458451, 1065880878, SPACE), Trouble { dev: 0, what: Lost(0) }, settle(61)]);
}

// Whole random runs, by their number: too long to cut down by hand. Each
// took a version the person never saw for one they had, and removed or
// replaced it
fn run_passes(seed: u64, space: bool) {
    let model = Storage { cfg: Config { space, ..Default::default() }, ..Default::default() };
    let o = run_seed(&model, seed, true);
    assert_eq!(o.kind(), None, "{:?}\n{}", o.failure, o.story.join("\n"));
}

#[test]
fn the_name_a_moved_file_left_is_never_its_deletion() {
    run_passes(30165239987179572, false);
}

#[test]
fn a_file_put_in_anothers_place_is_no_later_version_of_it() {
    run_passes(7000107918, false);
}

#[test]
fn a_file_saved_on_elsewhere_stays_known_where_it_is() {
    run_passes(7000149945, true);
}

#[test]
fn a_version_never_seen_is_not_deleted_when_a_change_there_is_dropped() {
    run_passes(7000132595, true);
    run_passes(7000138539, true);
}

#[test]
fn a_file_storage_puts_where_its_move_goes_has_arrived() {
    run_passes(9300030586, true);
}

#[test]
fn new_bytes_on_a_version_replaced_since_are_a_file_of_their_own() {
    run_passes(9300048314, true);
}

#[test]
fn a_save_on_a_moved_file_never_takes_a_newer_one_with_it() {
    run_passes(12000054291, true);
    // and still replaces what it was moved over
    run_passes(11000084073, true);
    run_passes(12000036722, true);
}

// A file moved out of a space onto a name where one of the same bytes lay, that
// another device had replaced by then
#[test]
fn equal_bytes_never_make_two_files_one() {
    run_passes(14000060747, true);
}

// Runs the judge was too strict on, by the rule it lacked
// (docs/design/storage-sim.md, What the judge allows)
#[test]
fn judge_a_version_two_devices_saved_over_is_not_followed() {
    for seed in [7000020540, 7000051640, 7000072002, 7000101321, 7000117814, 9100020435, 9100025499, 9100026821, 9100047164] {
        run_passes(seed, true);
    }
}

#[test]
fn judge_a_file_out_of_a_space_stays_one_when_moved_again_or_written_on() {
    for seed in [7000001061, 7000012466, 7000015059, 7000066124, 9100004772] {
        run_passes(seed, true);
    }
}

#[test]
fn judge_the_same_bytes_again_are_another_version() {
    run_passes(7000062380, true);
}

#[test]
fn judge_a_file_hidden_under_a_new_one_is_not_removed_with_it() {
    run_passes(7000068740, false);
    run_passes(40415012944760549, true);
    run_passes(40415012944760549, false);
}

#[test]
fn judge_a_moved_file_that_shows_a_newer_save_is_still_the_moved_file() {
    run_passes(11000056134, true);
    run_passes(12000029901, true);
}

#[test]
fn judge_a_conflict_copy_may_have_another_copys_name() {
    run_passes(11000076504, false);
}

// another device had renamed the file saved here: the save became a file of its
// own, and the one renamed was deleted under its new name while a third took the
// save's place
#[test]
fn a_deletion_keeps_its_file_when_a_save_parts_from_it() {
    run_passes(18000090571, true);
}

// a new file over a conflict copy that had taken the plain name was renamed
// away, then the folder: the copy goes along
#[test]
fn a_file_under_one_renamed_away_goes_with_its_folder() {
    run_passes(18000000327, false);
}

// a file renamed here, saved elsewhere meanwhile, and written here on what was
// seen: the save made elsewhere stays, whatever is put at the name it left
#[test]
fn a_save_elsewhere_is_not_replaced_by_what_takes_its_name() {
    run_passes(28000022002, true);
}

// two files of the same bytes: the deletion sent before the quit takes one, and
// the other has its name then
#[test]
fn judge_a_file_of_the_same_bytes_is_not_the_one_deleted() {
    run_passes(53000025890, true);
}

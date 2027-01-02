# Photos' settings, as built

What is built of "Settings of Photos: the spec" ([photos.md](photos.md)).

Built: the page (**Photos settings** in the header's menu, as in every app with settings of its
own; app/web/screens/photos/settings.js) and what every switch stands on. Backup has its
own page, and Trash keeps its days in Trash. The lines are one list
(`SWITCHES`, core/photos/store/src/switches.rs), and the page shows those whose work is
`built`. Whatever works by itself asks `photos_switches::on` first, and names there what
deletes its work (`WORK`). What the person set is one small record of the account's,
`photos/switches`.

| Threat | Met by | Tested |
| --- | --- | --- |
| Turned off on one device, another goes on or keeps what it worked out | each sync looks at the switches and deletes the work of those that are off | `photos_a_switch_turned_off_holds_on_the_other_device_and_its_work_is_deleted_there` |
| A record that cannot be read turns everything on again | nothing works until it reads, and it is not written over | `a_record_that_does_not_read_turns_nothing_on_and_is_left_as_it_is` |
| Two devices set switches apart, or one's clock is wrong | joined line by line from what both began with; the later holds, off where that does not tell | `what_two_devices_set_apart_is_joined`, `a_device_whose_clock_is_behind_still_turns_it_off` |

Open: a line of the spec whose work is not built is not shown. A session that builds one turns
its `built` on and names in `WORK` what deletes its work.

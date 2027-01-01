# Photos, what follows a change

A photo is hidden or shown, goes to Trash or comes back, or is deleted for good.
What other parts of Photos keep of it (its glance on the grid, a draft, a memory,
its place in the family library) follows, whichever way the change came in.
Photos' design is [photos.md](photos.md).

**One way through** (`app/photos/src/photos_after.rs`)

- `after(device, now, ids)` tells every part: `now` is `Hidden`, `Shown`,
  `Trashed`, `Restored` or `Gone`, and `ids` are the photos it was done to, not
  those asked for.
- A part has one line in `PARTS`: its name, and a function of its own file that is
  given `After { device, lib, now, ids }`. The library stands as it is after the
  change and nobody holds it, so a part may change it again. The person waits for
  what is in the line; what takes long goes on with `device.behind`.
- A part that fails is logged, and the others are told all the same.

**The ways in**

| The change | Goes through |
| --- | --- |
| one photo, many, Undo, a program, an import that takes one out of Trash | `photos_many::each` (or `many`, which checks first), which makes the change and calls `after`. One photo is many of one. |
| emptying Trash, the weekly pass | `photos_after::around`, which finds the photos by how the library stood before |
| another device's change, read from the boxes | `photos_after::refresh`, the same way. A photo is taken for deleted only when everything of the library could be read. |

Who calls these holds no change of the library (`p.write()`). Where a change takes
other photos with it (the parts of a stack), their ids are told too.

**What a part holds in memory** (`app/photos/src/photos_parts.rs`)

- `parts(device)?.of::<Mine>()` gives the one `Mine` of the open library, made when
  it is first asked for. `Opened` needs no field for it.
- `Mine` says what goes when the device locks (`locked`), what goes when Hidden is
  closed (`hidden_closed`), and for the tests whether it holds a photo (`holds`).
  None has a default, so a new part does not build without saying it.

| Threat | Met by | Tested (`photos_after_tests.rs`) |
| --- | --- | --- |
| A hidden photo is still seen in something small kept of it, as its glance | every way in tells every part | `a_hidden_photo_is_kept_nowhere_however_it_was_hidden`, `an_import_shows_nothing_of_a_hidden_photo` |
| The family library keeps a photo that was hidden | `photos_giving::after`, behind the window. Asked for while a round runs, it goes round again | `a_photo_hidden_in_any_way_leaves_the_family_library` (e2e_giving.rs), over the same list of ways |
| A new part keeps something and has no line | the same test reads every record kept on this device and every part's memory, whoever wrote it, and looks for the photo | it fails for one that is made behind the window (`photos_prefetch`) or by what the test does |
| A new way in tells nobody | the changes are made in two files alone; another that must make one itself is named in `TELL` in the test | `nothing_else_hides_trashes_or_deletes_photos`, `every_way_in_tells_which_photos_and_what_was_done` |
| A part's memory outlives a lock | dropped with the library, and cleared for whoever still holds it | `what_a_part_holds_is_one_while_the_library_is_open_and_gone_at_a_lock` |

A record that may name a hidden photo is listed in `MAY` in the test, with why.
`HIDES` there is the list of ways to hide: a part that keeps something the test does
not reach, as a shared album's entries, runs its own test over the same list.

Not through here: an edit, a caption, a favourite, a date or a place. Nothing that
is hidden is let out by them.

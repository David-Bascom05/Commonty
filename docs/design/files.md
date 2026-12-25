# Files

The Files app: the person's own files, in folders. It sits on storage
(storage.md) for the bytes, versions and conflicts, on layers.md for what an
app may do, and beside files-drive.md, the same files in the system's own
file manager.

## Names

The apps and the person keep their files in one storage, under one flat set
of names. `app/core/src/names.rs` alone says whose a name is, and everything
that shows, reads or writes the person's files goes through it.

- An app writes only names it declares in `KEEPS`, there, each with the exact
  shape of its ids. Those are its own (`apps::own_file`), left out of Files,
  search and programs (`apps::hidden_from_files`). It reads and frees no other.
- Everything else is the person's. A folder of theirs may be called anything:
  `photos`, `music` or `projects` is an ordinary folder at its own name.
- Only a person's file whose very name an app would take for its own
  (`photos/state`, or anything under `mail/`, `git/` or `.commonty/`) is kept
  with a `~` before it, and shown without.
- A device that knows nothing of this shows those few with the `~`.
- Shared spaces need none of this: their files have a storage of their own.

| What could go wrong | What holds it | Test |
|---|---|---|
| a person's file takes the name of an app's | it is kept at the reserved name | `a_folder_called_like_any_app_is_the_persons`; `a_folder_called_like_an_app_is_the_persons_on_every_device` |
| a person's file is hidden as an app's | only a declared name is an app's | `a_file_an_earlier_version_put_in_an_apps_folder_is_the_persons` |
| a person's file in a folder called `photos` is freed as Photos' own | the app lists its own names only | `an_app_lists_its_own_files_alone` |
| an app's file is read, changed or deleted as a person's | a name finds only the person's | `an_apps_own_names_are_not_the_persons` |
| an app writes a name it did not declare: it shows in Files | the app's own tests look at all it kept | `photos_answer_only_unlocked_and_hidden_ones_ask_again`, `movies_add_a_silent_video_list_and_play_it` |
| two files show under one name | a name has one place | `every_name_comes_back_as_it_was_given` |

## Changes

`app/device/src/files.rs` makes them, in the names the person sees; a folder
is named with a slash after it.

- New folder, rename, move, delete and put back are each one change in
  storage: all of it or none.
- A change goes before the rest of a sync and is never refused for one.
  Reading never waits.
- Nothing is written over. A name that is taken becomes "name (2)".
- A file and a folder may have the same name, when two devices made one each:
  both show, and each is renamed, moved and deleted by itself.
- A folder whose last file is moved out or deleted stays.
- Delete answers with what brings it all back, folders too: Undo hands it in
  again as it is; a move does too. Trash is storage's own history: a file whose newest version
  is a deletion, until the history rules let it go.
- Only the person's own files, for now; not those in a shared space.

| What could go wrong | What holds it | Test (`files.rs`) |
|---|---|---|
| a folder shares its place with an app's files, which move or go with it | exactly the person's files are named to storage | `an_apps_files_stay_when_the_persons_folder_of_its_name_moves` |
| a move or a put back writes over another file | a free name is found first | `nothing_is_written_over_by_a_move_or_a_rename`, `what_was_deleted_is_in_trash_and_comes_back` |
| half of a change is done | one log record | `a_folder_is_made_renamed_moved_and_keeps_its_files`; `exactly_the_files_named_move_and_go` (storage) |
| a name that climbs out of a folder | storage refuses it | the same |
| a file and a folder of one name meet, from two devices | both are kept, each whole, under that name; a picked one is told apart by its slash | `a_file_and_a_folder_of_one_name_from_two_devices_are_both_kept_whole` |
| a change is lost to a sync under way, or waits for a box | the sync gives way | `a_change_asked_during_a_sync_is_made`, `a_change_goes_before_the_rest_of_a_sync` |
| a change the device has not answered is lost when the app closes, quits or is locked | the window says what it holds (`leaving.js`), waits, then asks | `files-test.js` |
| what is done next meets another file than the one shown | the page names a file as the device does, and follows what it answers | `files-test.js` |
| a file too large to show is read whole | its size is looked at first | `a_file_too_large_to_show_is_not_read` |

## Screen

`app/web/screens/files/`: `files.js` draws, `store.js` holds what is shown and
sends the changes, `kinds.js` says which viewer opens what, `view.js` opens one
file. A new viewer is one line in `kinds.js`.

- A change shows as done at once. The device is asked one change at a time, in
  the order made; what is read meanwhile is shown with the changes still
  waiting. One that is refused is taken back and said.
- Undo works before the device has answered the delete.
- The apps' own files are a place of their own in the sidebar, shown by a
  switch in Files' settings (`filesApps`, kept on this device). They can be
  looked through, not changed.
- Names and lists are dropped at a lock.
- Nothing is drawn over a name being typed or things being carried.

| What could go wrong | What holds it | Test |
|---|---|---|
| a list read during a change shows the old names again | changes not answered yet are laid over each read | the walk's `FilesNewFolder` to `FilesSynced`, under a sync that does not end |
| a change is made to an app's file | it is not offered, and the device refuses it | `the_apps_files_are_listed_on_the_switch_alone_and_never_changed` |
| a locked app answers | every action is refused | `doortest.rs`, rows `files` |

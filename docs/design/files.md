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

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
  shape of its ids. Files leaves those out.
- A person's folder may be called anything. One called like an app's
  (`photos`, `movies`, `git`, `mail`, any other) is kept with a `~` before it
  and shown without: `photos/cat.jpg` lies at `~photos/cat.jpg`. An app that
  comes later is covered too, since its folder is declared with it.
- A device that knows nothing of this shows such a folder as `~photos`. What
  it saves in a plain `photos` is none of the app's names, so it is the
  person's: shown, opened and saved where it lies, one file for both
  devices. If the same name is at both places, that one shows as "name (2)".
- Shared spaces need none of this: their files have a storage of their own.

| What could go wrong | What holds it | Test |
|---|---|---|
| a person's file takes the name of an app's | it is kept at the reserved name | `a_folder_called_like_any_app_is_never_that_apps`; `a_folder_called_like_an_app_is_the_persons_on_every_device` |
| a person's file is hidden as an app's | only a declared name is an app's | `a_file_an_earlier_version_put_in_an_apps_folder_is_the_persons` |
| an app's file is read, changed or deleted as a person's | a name finds only the person's | `an_apps_own_names_are_not_the_persons` |
| an app writes a name it did not declare: it shows in Files | the app's own tests look at all it kept | `photos_answer_only_unlocked_and_hidden_ones_ask_again`, `movies_add_a_silent_video_list_and_play_it` |
| two files show under one name | the second gets a number, and is found by it | `one_at_each_place_are_both_shown_and_found` |

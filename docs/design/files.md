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
| an app writes a name it did not declare: it shows in Files | the app's own tests look at all it kept | `photos_answer_only_unlocked_and_hidden_ones_ask_again`, `movies_add_a_silent_video_list_and_play_it`, `nothing_dictation_keeps_shows_in_files_and_a_folder_called_dictation_stays_the_persons` |
| two files show under one name | a name has one place | `every_name_comes_back_as_it_was_given` |

## Changes

`app/device/src/files.rs` makes them, in the names the person sees; a folder
is named with a slash after it.

- `ARRANGES` is on: a folder's own entry, a version that goes on under another
  name and a reserved name (Names) are written. App 0.14 reads a renamed or
  moved file under its new name alone, and can save and delete it there. It
  shows an empty folder as an empty file it cannot open, and a reserved name
  with its `~`. A file changed on another device under its old name before
  it knew of the move stays there beside the moved one: neither is lost.
- Off, none of these is written: New folder, rename and move are not offered, a
  folder is there as long as a file is in it, a new file whose name would be
  reserved is refused, and what another device wrote of them is read, and never
  changed.
- New folder, rename, move, delete and put back are each one change in
  storage: all of it or none.
- A change goes before the rest of a sync and is never refused for one.
  Reading never waits.
- Nothing is written over. A name that is taken becomes "name (2)".
- A file and a folder may have the same name, when two devices made one each:
  both show, and each is renamed, moved and deleted by itself.
- A folder whose last file is moved out or deleted stays.
- Delete answers with what brings it all back, folders too: Undo hands it in
  again as it is; a move does too.
- Trash is storage's own history (`Client::deleted`): each version somebody
  deleted that nothing was made from since, until the history rules let it go. Two
  conflict copies are two rows. Put back, each is what it was: a copy stands
  beside the file that has its name.
- A file changed and then renamed is shown as it was, under its old name,
  until its new contents are on the boxes (storage's `arrival.rs`).
- Only the person's own files. In a shared space files are added, renamed and
  moved within a shared folder, and deleted into that space's own Trash (Shared
  spaces, below).

| What could go wrong | What holds it | Test (`files.rs`) |
|---|---|---|
| something earlier versions never stored is written before it is agreed on | `ARRANGES`, asked at every such place | `with_arranging_off_nothing_is_written_in_the_new_form`, `without_arranging_only_files_and_deletions_are_stored` |
| a device with it off spoils what one with it on wrote | such an entry is only read | `with_arranging_off_another_devices_new_form_is_read_and_left_as_it_is` |
| a folder shares its place with an app's files, which move or go with it | exactly the person's files are named to storage | `an_apps_files_stay_when_the_persons_folder_of_its_name_moves` |
| a move or a put back writes over another file | a free name is found first | `nothing_is_written_over_by_a_move_or_a_rename`, `what_was_deleted_is_in_trash_and_comes_back` |
| something deleted is neither in the list nor in Trash: a conflict copy, or a file two devices deleted, one of which had changed it | Trash asks of each version, not of each name | storage's `tests/trash.rs`, every order on two and three devices; `a_deleted_copy_is_in_trash_by_itself_and_comes_back_as_it_was` |
| a file is changed and renamed, and the device is lost before the contents are there | the old name's deletion waits for the new version | `a_file_changed_and_renamed_stays_until_its_contents_are_there` (storage) |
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
- What Photos keeps has ids for names, so Files shows its photos instead, by
  names Photos makes from its own library (`photos_named.rs`): the file's own
  name, or when it was taken, in `Photos/2026/12 December`. Two of one name
  are told apart by a number, the earlier taken first. Nothing stored is
  renamed. Hidden photos and Trash are left out. One opens in Photos' viewer
  with nothing there that changes it.
- Movies and Music the same way (`movies_named.rs`, `music_named.rs`): a film
  is `Movies/Arrival (2016)/<its file's name>`, an episode is in
  `Movies/<show>/Season 1`, a song is `Music/<artist>/<album>/01 <title>`, by
  its tags as last edited. The first added keeps the plain name. Trash and the
  apps' own records are left out. One opens in Movies or Music.
- A search that finds nothing offers to show the apps' folders: a photo added
  in Photos is looked for in Files too. New is beside every list of the
  person's own; from a search, Recent or Trash it puts things in My files.
- A folder has the size of what is in it. Today's files have their hour. In
  the grid and on a phone, where no columns are, Sort is a menu.
- Names and lists are dropped at a lock.
- Nothing is drawn over a name being typed or things being carried.

| What could go wrong | What holds it | Test |
|---|---|---|
| a list read during a change shows the old names again | changes not answered yet are laid over each read | the walk's `FilesNewFolder` to `FilesSynced`, under a sync that does not end |
| a change is made to an app's file | it is not offered, and the device refuses it | `the_apps_files_are_listed_on_the_switch_alone_and_never_changed` |
| a photo called as one of the person's files is deleted for it | photos go by their id, and no change takes an app's file | `files-test.js` |
| a hidden photo's name shows in Files | the names are the timeline's, whether Hidden is open or not | `photos_are_named_for_files_and_nothing_stored_changes` |
| a locked app answers | every action is refused | `doortest.rs`, rows `files` |

## Uploads

`app/device/src/uploads.rs` keeps the queue; the files go in one after another
behind the window, each step by step (storage.md, Taking in a large file).

- The paths come from the system's own dialog or a drop. The page names none.
- The queue is also a sealed list on this device's disk
  (`uploads_list.rs`): paths, names, answers and how far it is, never the
  bytes. After a crash, a power cut, a lock or a restart it goes on by itself
  at the next unlock. One that is no longer on the computer says so in its row,
  and can be tried again when it is back.
- The list may be behind what is in, by the quarter of a second between two
  writes, or by what a power cut took off its end. So a file taken up again is
  first compared with the one in storage of its name: the same bytes are in.
- A folder goes in whole. A link inside it is never followed; an empty folder
  goes in too, but stays out with `ARRANGES` off. What stays out is named at
  the end, until the person closes the line.
- A name already there asks in its own row: keep both, a new version, or skip.
  The others go on.
- One that fails says why in its row, and can be tried again. So does one
  that changed while it was read.
- With no room, on this computer or in the account, the queue pauses and says
  it once. A file of 64 MB or more is held against the room left first; the
  person may go on with it all the same, as some of it may be here already.
- A sync holds nothing up: what is dropped shows at once, and goes in when the
  storage is free.
- A lock ends the queue in memory. Before a person locks, closes or quits
  with files still to come in, they are asked; the app locks by itself all the
  same.
- The page looks at the queue by itself, and that counts as nobody's doing.
  A look changes the uploads' own rows and the line below, no other.
- What a phone's picker gives is opened when its turn comes and read part by
  part (`app/shared/take`, `picked.rs`), so a film goes in like a photo. After a
  lock or a crash those not in yet are named, to be picked again.

| What could go wrong | What holds it | Test (`uploads.rs`) |
|---|---|---|
| a page reads a file of the computer by naming it | no action takes a path | `Action` in `files.rs` has none |
| a link in a dropped folder brings in a file from elsewhere | links in it are left out | `a_folder_goes_in_whole_with_its_empty_ones_and_without_links` |
| a dropped folder called `photos` lands among an app's files | it is kept at the person's place | the same |
| a file is written over | it asks first; a new version keeps the one before | `a_name_that_is_taken_asks_and_holds_up_nothing` |
| a sync that an upload waits for brings in a file of its name | it is saved as a new file, beside that, unless a new version was asked for | `a_name_that_comes_in_with_the_sync_it_waits_for_is_not_written_over` |
| a step that waited past a lock saves in the next sitting | the sitting is compared again once it has the storage | `a_step_that_waited_past_a_lock_does_nothing_in_the_next_sitting` (`e2e_take.rs`) |
| some of the old and some of the new of a file is saved | its size and time are compared before it is saved | `a_file_that_changes_while_it_is_read_does_not_go_in` |
| a cloud app on the phone breaks off in the middle of a file | one that ends before the size it was said to have does not go in | `what_a_picker_gave_is_opened_in_its_turn_and_a_stream_cut_short_does_not_go_in` |
| every file left fails one by one on a full disk | the queue waits at the first | `with_no_room_the_queue_waits_and_goes_on_when_there_is_some` |
| Stop is pressed while a folder is still being looked through | nothing more of it is queued | `a_folder_stopped_while_it_is_read_does_not_come_and_comes_whole_when_given_again` |
| the app stays unlocked because uploads run | the page's own asking is not a person's | `what_the_page_asks_by_itself_is_not_the_persons_doing` (`files.rs`) |
| a click is lost, or the page held, while many files are listed | rows stay as they are | `files-test.js` |
| a folder is renamed or moved while files are still to come into it, here or on another device | the queue knows the folder by one stored version in it (`uploads_folder.rs`) and follows where that went, before each file and after it; what is still to come is renamed in the list | `an_upload_goes_on_in_its_folder_wherever_that_is_called_to`, `a_file_half_in_when_its_folder_is_renamed_goes_with_it`, `a_folder_another_device_renames_takes_the_rest_of_the_upload_with_it`, `an_upload_into_a_folder_renamed_before_any_of_it_is_in_goes_there` |
| one file moved out of the folder takes the upload with it | only a whole folder is followed | `an_upload_does_not_follow_a_file_out_of_its_folder` |
| names stay in memory after a lock | the queue is the sitting's | `uploads_wait_for_a_sync_and_end_at_a_lock` |
| the app is killed in the middle of a folder: part of it is there and nothing says so | the list on the disk | `a_folder_goes_on_after_the_app_was_killed_in_the_middle`, `a_folder_not_looked_through_yet_comes_whole_after_a_crash` |
| after a crash a file is in twice, or asked about though it is the same | it is compared with the one there | `a_list_cut_off_anywhere_puts_nothing_in_twice` |
| what was answered or stopped is forgotten | on the disk before the page has its answer | `answers_and_a_stop_stand_after_a_crash` |
| names of the computer's files are read off the disk | each record is sealed to the device's key | `what_a_picker_gave_is_named_after_a_crash_and_the_list_is_sealed` |
| a link or an empty folder is left out and nobody knows | they are named at the end | `links_are_named_at_the_end_and_empty_folders_kept_or_named` |

## Watched folders

Folders of this computer whose new files go into Files by themselves
(`app/device/src/from_folders.rs`), looked through after each unlock and every
five minutes while unlocked. Photos and Movies share how they are looked
through (`app/shared/take`, `watched.rs`). Computers only.

- One way: nothing in a folder is changed or deleted. A file deleted there
  stays in Files; one deleted in Files comes back only once it is changed there.
- A folder comes in under its own name, with the folders in it. Where one was
  renamed or moved in Files, what is new goes along: it is followed as an
  upload's folder is.
- A file changed on the computer is the next version of the one made from it,
  on top of the version that was taken: what was changed in Files since stands
  beside it.
- Another document saved under an old name is a file of its own (`same.rs`): a
  scanner calls each one `scan.pdf`. It is the same one when three quarters of
  what was taken stand in it still, or, in the same file on the disk, half of
  its lines, or when it is of a kind its program writes anew at each save
  (Word, Excel, a drawing). Blank areas, the white of a page or the silence of
  a memo, do not count. In doubt there are two files, also where the old bytes
  cannot be read within 30 seconds: a scan that waited for a box would be gone
  with the next one.
- Hidden files, links, a browser's unfinished downloads and what programs
  leave for themselves stay out. A file changed in the last minute waits.
- What the person uploads goes first. With no room the pass ends.
- What is kept of it (`from-folders`: the folders, what was taken and where it
  went) is sealed to the device's key and stays on this device. The page gets
  the folders' names, never a path.

| What could go wrong | What holds it | Test (`from_folders/tests.rs`) |
|---|---|---|
| a file in Files is written over | a new file goes beside one of its name, a changed one on the version it came from | `nothing_in_files_is_written_over_and_nothing_comes_twice`, `what_is_new_or_changed_comes_in_once_and_the_folder_is_only_read` |
| another document under an old name takes the old one's place, or that of what it was renamed to | it is compared with what was taken | `another_document_under_an_old_name_is_a_file_of_its_own`, `a_change_is_told_from_another_document` (`same.rs`) |
| a scan waits for a box that is away, and the next is saved over it | what cannot be compared is a file of its own | `one_whose_old_bytes_cannot_be_read_comes_in_as_a_file_of_its_own` |
| two scans are taken for one, as both are mostly white | long runs of the same bytes do not count | `blank_areas_say_nothing` (`same.rs`) |
| a file comes in twice after a crash | one there of its name with the same bytes is the one | the first of these |
| something renamed in Files comes back under its old name | the version it became is followed | `what_was_renamed_in_files_is_followed_there` |
| Commonty's own folder is watched and comes into itself without end | it is refused, and left out inside another | `files_never_comes_into_itself_and_no_file_is_in_two_folders` |
| a link brings in a file from elsewhere | links are not followed | `what_is_new_or_changed_comes_in_once_and_the_folder_is_only_read` |
| half a file goes in | it waits a minute, and its size and time are compared at its end | `one_that_changes_while_it_is_read_does_not_go_in` |
| a file is left out and nobody knows | it is named with why | `one_that_cannot_be_read_is_said_and_the_rest_come` |
| names of the computer's files are read off the disk | sealed to the device's key | `what_is_known_is_sealed_and_goes_on_after_a_restart` |

## Opening

A file's bytes come by address from the window's `photo:` scheme, a part at a
time (`app/device/src/files_open.rs`). An address carries this sitting's token
and the file's time and size, so a changed file has a new one.

- **Pictures** are drawn on the device at the size they are shown
  (`app/tauri/src/files_pictures.rs`, with Photos' renderer): the grid's and
  the list's small ones. JPEG, PNG, GIF, WebP and camera raw. An open picture
  is drawn by the page (previews.md, A file open), and one too large for it
  by the device.
  The page asks for small ones four at a time, near the view only
  (`small.js`). They stay on this disk, 256 MB of them, so a file is read
  whole for one once.
- **Video** plays as Photos plays it, by parts: MP4 and MOV. **Sound** is read
  whole, then played, up to 300 MB.
- 3D models, drawings, circuit boards and tables open as in Git and Mail.
- What no viewer takes shows its name and kind.
- In a shared space only text, code and Markdown open, and a table as its text.

| What could go wrong | What holds it | Test |
|---|---|---|
| an address outlives a lock | the token is the sitting's | `a_file_is_opened_by_this_sittings_address_a_part_at_a_time` |
| an app's own file is opened by its address | only the person's names are looked up | the same |
| a crafted picture asks for all the memory | the renderer's bound on pixels, 100 MB a file, two at once | `no_more_are_drawn_at_once_than_there_are_places` |
| small pictures on the disk show what the files are | each is sealed, under a name that is a keyed hash | `small_pictures_are_on_disk_sealed_and_within_a_bound` |
| kept pictures fill the memory | 64 MB, the oldest go first, none after a lock | `the_oldest_pictures_go_first_and_the_bound_holds` |

## Downloads

`app/device/src/downloads.rs`: files and folders saved to this computer, one
after another behind the window. One file goes to the very place chosen in the
system's dialog, several or a folder into the folder chosen.

- Each is written beside its place and put there whole, with its date.
- Nothing there is written over but the one file the dialog asked about.
- An open file has Save in its bar, and says under it how far it is and why it
  is not saved.
- One that is not saved is told with why, and can be tried again; the rest go on.
- A lock or Stop ends it; what is saved stays.
- On a phone: one file at a time, of any size. Its dialog gives a place without
  a path, and nothing can be written beside that: a part of a file is there while
  it comes. One that nobody will finish (Stop, a lock) is taken away again; if the
  phone ends the app in the middle, it stays.

| What could go wrong | What holds it | Test (`downloads.rs`) |
|---|---|---|
| a file's name leads out of the folder chosen | each part is made a plain name | `names_stay_inside_the_folder_chosen` |
| a file of the computer is written over | the name is held before it is taken | `files_and_folders_are_saved_whole_and_over_nothing` |
| half a file looks whole | it has its name only once it is all there | `stopped_or_locked_no_half_file_is_left` |
| half a file stays on the phone | the place takes it away again unless it is whole | `into_a_place_without_a_path_a_file_is_saved_whole_or_not_at_all` |
| a missing file goes unnoticed | it is counted and named | `one_that_cannot_be_saved_is_told_and_the_rest_are_saved` |
| a page writes where it likes | no action takes a path | `Action` in `files.rs` has none |

## Stars

A star is a small file of its own, `.commonty/files/stars/<hash of the name>`,
that holds the name it is on. The list tells by the hash alone what has one, and
reads none of them. A Commonty from before Files hid the apps' own files shows
them under `.commonty`. A star goes along when that is renamed or moved, and
waits while it is in Trash.

| What could go wrong | What holds it | Test |
|---|---|---|
| two devices star at once and one star is lost | each star is its own file | by its form |
| a rename or a move loses it | the change that moves the file moves its star after | `a_star_stays_with_what_it_is_on` |

## Copies and versions

- A copy points at the same content: nothing is read or sent again
  (`copy_all` in storage's `drive.rs`). It is a file of its own from then on.
- Ctrl+C and Ctrl+V copy in Files, between folders, until a lock.
- Details list a file's versions, also those from before it was renamed. One
  put back becomes the newest; the others stay.

| What could go wrong | What holds it | Test |
|---|---|---|
| a copy is written over a file | storage refuses a name that is taken | `a_copy_shares_its_chunks_and_goes_its_own_way` |
| some of the files are copied and not the rest | one commit or none | the same |
| another file's version, or an app's, is put back over this one | only the file's own history is taken | `an_earlier_version_comes_back_and_none_is_lost` |

## Two versions

A file that two people, or two devices, changed at once is kept twice. The
one that came later stands beside the other, shown as
`plan (ann's version, 26 Dec 16.20).txt`: whose it is, and when it was saved,
where this computer is. The time has a full stop: Windows takes no colon in a
name. A second one of the same person and minute ends in `, 2`.

- In a shared space that is the file's name, given once by the device that
  saved it, so every device and every version of the app shows the same one.
- App 0.14 and earlier named it `plan.txt.conflict-` and a long number, and
  those that still run do. Such a file keeps that name; the list has a `label`
  for it, by its signed author, and Files and Search show that. No screen
  shows the number.
- In one's own files nothing is stored: storage's
  `plan (conflict from laptop).txt` (index.rs, `conflict_name`) is shown as
  `plan (laptop's version, 26 Dec 16.20).txt`. It is still asked for by
  storage's name.

| What could go wrong | What holds it | Test |
|---|---|---|
| a save goes over another person's | it gets a name of its own, never one that is taken | `a_file_two_people_changed_is_kept_twice_under_names_a_person_reads` (`app/org`); `durable_shared_file_intents_preserve_concurrent_versions_and_retry_idempotently` |
| a save whose answer was lost is stored twice | a file of that name with the same bytes is that save | the second of these |
| one's own second version cannot be opened by the name it is shown by | the page asks by the name it has | `a_file_changed_on_two_devices_is_listed_twice_by_names_a_person_reads` |
| the long number is seen before the list is read | the name itself is read without it | `files-test.js` |

## Shared spaces

`SPACE_WRITES` (`app/device/src/shared.rs`) is off until large spaces keep
their lists in parts: nothing is put into a space, renamed, moved or
deleted there, from the window, the drive or the terminal, and the window does
not offer it.
Reading a space, and Who has it, are as they are. Off, each way in is refused
and keeps nothing for later (`with_space_writes_off_nothing_goes_into_a_space`).
The rest of this part is how it is once it is on.

"Share with" gives a space a copy of a file or folder as it is now; uploads
and drops go into the space that is open. Only where the person may
write. Each file goes through the uploads' queue, is sealed on this device
(shared-content.md), and is sent behind the window; one that cannot be sent now
goes with the space's next round, also after a restart.

- "Share with" asks first: the space, and who can read each file or folder
  there. A folder that is there already has its own readers.
- The page sends the space it shows with every file it adds. Another one is
  open by then: nothing is added.
- The question also says who can change what is given and who can only open
  it. In the space, Details lists the same under Who has it. Someone who was
  given a file without being in the space is told of nobody else.
- Pages and Projects keep a space's pages and issues in the same service, under
  `.commonty/pages/` and `.commonty/projects/`. Files does not list them (nor
  `.commonty/computers/`, a computer's backups, were they in a space), say
  who has them, delete them or put anything there (given.rs, `an_apps`;
  `what_was_given_to_a_shared_space_says_who_has_it`).
- Delete is there once the device says `bins` in the space's list. It goes to
  that space's Trash, where whoever may write there puts it back
  (shared-content.md, Trash).
- Nothing new is stored in a space: a file given is the same edit of its
  list as in app 0.14. That version shows it and opens it, and gives none itself.
- A change saved offline whose file somebody else deleted or renamed by then
  waits, and a line in Files says so in every list, whichever space is open,
  until the person chooses. The device's queue holds it and tells the page:
  `uploads` has `waits: [{ id, space, name, now }]`, `now` the name the file
  has since, null when it is deleted. The page answers with
  `{ do: "place", id, to }`: `now` a new version of the renamed one, `again`
  a file of its old name there, `mine` My files, `none` thrown away (asked
  twice). The answer is what `uploads` answers, without that save once it is
  placed. One that cannot be placed stays in `waits`. It holds up no other,
  and is there again after a restart.
- Rename, F2, Move and dragging work in a space as in one's own files, where
  the person may write, and Undo takes a move back. The page asks
  `{ do: "name", space, names: [{ thing, from, to }] }` by the item's id; a
  folder of several items is one entry for each. The answer has the names they
  got. A device that can says `renames` in the space's list. How it is kept
  and sent: shared-content.md, Renaming.
- One the space refuses keeps its row, with why, to try again or let go. It
  holds up no other, and is tried once more in the next sitting.

| What could go wrong | What holds it | Test |
|---|---|---|
| a file there is written over | a taken name becomes "name (2)"; one taken meanwhile is kept beside by the space | `files_given_to_a_shared_space_arrive_whole_and_over_nothing` (`app/org`) |
| more is given than was picked | exactly the picked files are read, one by one, by the names the person sees; an app's file has none | the same; `an_apps_own_names_are_not_the_persons` |
| one new folder gets two places in the space, and later files of it none | what this device is still sending into the folder counts; where two devices did it, a file is refused with why, not kept unsent | the same (the refusal by its form) |
| a file goes into another space than the one shown | the page names it, the device refuses any other | `files_go_into_the_space_the_page_names_or_nowhere` (`uploads.rs`); `files-test.js` |
| one click gives files to people the person did not think of | the readers are asked of the space's record and shown first | the first; `files-test.js` |
| somebody else's file is deleted with one's own | only files whose signed author is this person, looked at again as each goes | `what_was_given_to_a_shared_space_says_who_has_it_and_is_taken_back` (`app/org`); `files-test.js` |
| a newer file of the name goes in place of the one shown | its size and time are compared too | the same |
| taking back is lost when the network goes | it is kept until the space has it | the same |
| a refused file counts as given | its row says why until the person answers | `a_file_a_shared_space_refuses_keeps_its_row_and_holds_up_no_other` (`app/org`) |
| a refused file is tried again by every restart, and its refusal told again | why it was refused is kept with it: its row is there at once, and it is tried when the person says so | `a_refused_file_is_not_tried_again_by_a_restart` (`app/org`) |
| a space with no room is tried for ever and nobody is told | Files has one line for the space for as long as it is full, "acme is full. film.mp4 waits here."; each round tries again, nothing is thrown away, and files for other spaces go | `a_file_for_a_full_space_waits_and_goes_once_there_is_room` (`app/org`) |

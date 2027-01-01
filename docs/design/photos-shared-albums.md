# Shared albums and the family library

What is built of shared albums in Photos, how it is held to, and what is open.
What it is to be is in [photos.md](photos.md), Sharing.

## Likes and comments

Members who may add photos can like and comment on a photo and on the album.
The code is core/photos/store/src/talk.rs and app/photos/src/photos_talk.rs.

- Each member has one file in the album, `talk/<account>`: all they like and
  say there. It is sealed under the album's keys as its entries are. A box
  sees one more small object of the album that changes now and then.
- It counts only if the account in its name signed it: the same signature, in
  the access record, by which an album's entry counts. Pages judges each
  change in one shared text by its writer; here each writer has a file, so the
  file's signature is enough.
- What a device has read it joins with what it reads next. The later change
  of a comment or a like wins, and one taken back stays so. A member who puts
  an older file back, or takes one away, changes nothing for those who read
  the newer; the writer's own devices put it back.
- Who manages the album can remove anybody's comment. Their removals are a file
  of their own, `talk-off/<account>`, and count only if its signer might manage
  the album when they signed it.
- What a person does is written down on the device first, sealed, and shown at
  once as waiting. It goes into the album behind the window, or after the next
  unlock or sync.
- Somebody taken out of the album can write nothing more: the boxes refuse
  them, and nobody reads a file signed after. What they said before stays until
  a manager removes it.
- Somebody who may only view reads all of it and writes none: writing in an
  album's space needs the right to add.
- What a manager removed is no longer shown, but lies sealed in its writer's
  own file until they delete it.

Records (records.md) merges these things the same way, but does not yet tell an
app who wrote a field or keep a member from changing another's record, and no
box holds its logs yet. So the form stays behind one door: the app hands in
what the person did (`Act`) and shows what counts (`Talk`).

| Threat | Met by | Tested |
| --- | --- | --- |
| A member writes, changes or deletes in another's name | a file counts only as its own account signed it | `only_a_members_own_file_speaks_for_them` |
| A member puts an older file back, or takes one away | joined with what was read before; its writer's devices put it back | `words_written_over_taken_away_or_put_back_to_older_ones_stay_as_they_were` |
| Somebody who does not manage the album removes another's comment | removals count by the signer's right when they signed | `who_manages_takes_any_comment_out_and_nobody_else_does` |
| Two devices at once, or one offline, lose a comment or bring one back | each thing is joined by itself, in any order | `two_devices_at_once_lose_nothing_and_what_was_taken_back_stays_so`, `joining_is_the_same_in_any_order` |
| A box that does not answer makes a device write over what was said | an own file that does not come or read is never written over | `a_box_that_does_not_answer_or_a_file_that_does_not_read_is_never_written_over` |
| A hostile file shows what it should not, or too much | ids, lengths, counts and direction marks are checked before anything shows | `a_hostile_file_shows_nothing_it_should_not` |
| An older app drops what a newer one wrote | fields it does not know are kept | `what_a_newer_app_keeps_in_a_file_stays` |
| Somebody taken out goes on writing | the boxes refuse; what waited on their device is dropped and they are told | `members_like_and_comment_offline_too_and_who_is_taken_out_writes_nothing_more` |

## News

What others add to a shared album or the family library, and what they write
there, is said through the app's own notices (notifications.md): "Anna added 12
photos", "Ben commented". The code is core/photos/store/src/news.rs and
app/photos/src/photos_news.rs.

- Gathered: an album's news is one notice, said when nothing more came for two
  minutes, or after fifteen at the latest, and an hour apart at least. The next
  takes the place of the one before.
- Not said: likes, one's own doings on another device, what was there when the
  album was first read on this device, what was taken back before it was said,
  and what the person looked at meanwhile.
- The bell on an album's page turns its news off on this device. Photos'
  settings turn all of it off.
- A locked phone hears through the previews it has (feed.md, Notify-only key).
  A comment's preview says who commented and in which album, never what they
  wrote, and one device sends one an hour at most for an album. An album whose
  bell is off is quiet on the locked phone too. A phone whose Photos previews
  are off says "Something new" and no more.
- What a device remembers of it is its own, sealed: a record for each album,
  `shared/news/<album>`. A device that lost it says nothing of what was there before.

| Threat | Met by | Tested |
| --- | --- | --- |
| Many small changes nag | gathered, and an hour apart | `photos_that_come_one_by_one_are_one_notice`, `what_never_stops_coming_is_said_all_the_same` |
| Something is said twice, or after it was looked at | each thing is known by its mark once said or looked at | `what_was_looked_at_or_taken_back_is_not_said`, `what_did_not_read_for_a_while_is_no_news_when_it_does` |
| A new device says all an old album has | the first reading is no news | `an_album_read_for_the_first_time_has_no_news` |
| A locked screen shows a comment's words | the preview has none; a notice is quiet where the computer's lock is not watched (notifications.md) | core/feed's `notify` tests, `a_computer_that_does_not_lock_the_app_is_shown_no_words` |
| An album turned off is still said, on a locked phone too | asked of the settings at each notice; the phone's store marks it quiet | `what_others_did_is_one_notice_unless_it_was_looked_at_or_turned_off`, `the_store_keeps_preview_keys_only_for_services_turned_on` |

## What is new

An album's card and its page show what others added and wrote since the person
last looked, on any of their devices. The code is
core/photos/store/src/looked.rs and app/photos/src/photos_looked.rs.

- Looked at is what was on the screen: opening an album marks what is new in
  it, for as long as the person stays, and it is new no more on any device.
- An album never opened is said to be new, with no count.
- A record for each album in the person's own storage,
  `photos/looked/<album>`, holds a short mark of each thing looked at and not
  the thing itself. Two devices' marks are joined; marks of what left the album go.
- How much is new is counted from what the device holds, when the album or
  the record changed, and kept for the list, so the list waits for nothing.

| Threat | Met by | Tested |
| --- | --- | --- |
| Looked at on one device, new on the other | the record is the account's | `what_is_new_is_new_until_it_was_looked_at_on_any_device` |
| Two devices that look at once lose each other's marks | joined | `what_two_devices_saw_apart_is_both_either_way_round` |
| A record that does not come makes everything new, and is then written over | it is an error, not an empty record | `a_record_that_does_not_come_is_not_an_empty_one`, `a_damaged_record_is_never_taken_for_an_empty_one` |

## A shared photo

A photo of a shared album or the family library opens in the viewer the
library has: zoomed to its original's pixels, its likes and comments and its
details under it, arrows through the whole album. The code is
screens/photos/sharedphoto.js and app/photos/src/photos_shared_view.rs.

- Who added it is in the bar. The details are its date, size, camera, lens and
  exposure, read from the original once they are looked at.
- Where it was taken is not shown to members. The original they download or
  save still says so if its adder's file did: it is given byte for byte.
- Save to my Photos makes a copy in the person's own library, which stays when
  the photo leaves the album. Its id is made with the library's own key from
  the album's and the photo's: saved twice, or on two devices, it is one
  photo, and a box cannot tell that it came from the album. One in
  Trash stays there, and the person is told.

| Threat | Met by | Tested |
| --- | --- | --- |
| A member is shown where a photo was taken | the device's answer has no place in it | `a_shared_photo_is_zoomed_and_saved_once_as_it_was_taken_and_says_nothing_of_where` |
| A box links a saved copy to the album | its id is made with a key no box has | the same test |
| Saved twice, two photos | the same id each time | the same test |

## Photos that go in by themselves

A member may let new photos of theirs go into the family library by
themselves: all taken from a day on, or those in albums of their own they pick.
It is off until they turn it on, and how many go in now is said before. The
code is core/photos/store/src/giving.rs and app/photos/src/photos_giving.rs.

- The choice is the member's: a record in their own storage,
  `photos/giving/<library>`, which nobody else in the family can write. It
  counts on all their devices; of two devices' choices the later counts, and
  of two at once the one that gives less.
- A device puts them in after a sync, fifty at a time, and asks for the choice
  again before each fifty. One whose view of storage is over an hour old puts
  none in: another device may have hidden one.
- Hidden photos and those in Trash never go in, and a photo hidden later is
  taken out of the family library. An edited one does not go by itself: it has
  its original's date and may be for the person alone. They can add it.
- A photo that was ever in the library does not go in by itself again, so what
  its adder or a manager took out stays out. Short marks of them are in
  `photos/given/<library>/<n>`, sixteen files for each library.
- The library's page says what goes in by itself and how many of the photos
  are the member's own, and shows those alone, to take out.
- Turned off, nothing more goes in, and what is there stays.

| Threat | Met by | Tested |
| --- | --- | --- |
| A photo goes in that its member did not choose, or a hidden one | the choice is their own; each photo is looked at again just before | `only_what_a_person_chose_goes_into_the_family_library_and_what_comes_out_stays_out`, `a_choice_lets_in_what_it_names_and_never_a_hidden_photo_or_one_in_trash` |
| One taken out comes back | marked once it was in | the first of them |
| Turned off on one device, on again by another | the later choice counts | `the_later_choice_counts_and_of_two_at_once_the_one_that_gives_nothing` |
| A record that does not read lets photos in | nothing goes in then | `a_choice_that_does_not_come_lets_nothing_in` |
| An older app drops what a newer one wrote | fields it does not know are kept | `what_a_later_version_keeps_in_a_choice_stays` |

## A large shared album

An album of 5,000 photos, 20 members and 2,000 comments shows its first
photos, with their likes and comments, in under 100 ms from what the device
holds. The code is screens/photos/squares.js.

- Only the rows near the window are in the page. Those left out are room above
  and under them, so the page is as long as with all of them.
- The device answers from its sealed copy, with no box asked; the album is read
  again from the boxes behind, and drawn again only if something changed.

| Held to | Tested |
| --- | --- |
| The window: first photos and counts within 60 ms of the answers, under 200 squares in the page, the last photo at its end, back at the photo one came from | tests/window/photos.mjs |
| The device: the album and the counts on its photos within 40 ms | `an_album_of_5000_photos_and_2000_comments_is_answered_at_once_from_this_device` |

## An edited photo in an album

A shared album takes an edited photo as a picture drawn with the edit, whole
size: a file of its own, an entry of its own. Nothing of the original is in the
album or within its members' reach. The code is core/photos/store/src/drawn.rs
and app/photos/src/photos_copies.rs.

- **One function puts it there**, whoever asks (Add photos, the editor's Save, a
  program): `photos_copies::save(device, album, copies, picture)`. `picture` gives
  each as a JPEG. All of them are in the album when it returns, or none. It says
  each one's entry, and the entries of earlier pictures of the same photo there.
- **It is drawn in one way**: `copies::drawn` (core/photos/store/src/copies.rs),
  whatever brought the photo here.
- **Save asks where** (photos.md, Saving an edit). Beside the library's own albums
  the editor's menu names the shared ones the photo is in, where the person may
  add, as they were last read: "In Lake, with family". Where one does not take the
  copy, the copy is in the library all the same and the person is told why.
- **Only in my library** holds for good. Each copy's short mark is kept as a family
  library's are (`photos/given/`, under a name no library has), so that it goes
  into none by itself, also once its original is deleted and it is a file of its
  own that no edit shows to be a copy.
- **Nothing is replaced.** The original, where it is in the album, stays, and so
  does an earlier picture, until somebody takes it out. An entry never changes:
  another edit is another entry. The same picture saved twice is one.
- Only the picture, its colour profile and when it was taken are in the file. What
  else an editor left in it (place, camera, a small picture, words, a second
  picture) is taken out.
- It is kept in its adder's storage like a photo's files, and
  `photos/drawn/<album>/<id>` says which photo it was drawn from. That record is
  the adder's alone. Taken out of the album by its adder, file and record go.
- The photo in the library can go: what was drawn of it stays in the album.
- **An older app on another device of the same person** works out what members may
  open without the drawn pictures, as it does not know `photos/drawn/`. When a
  newer app next reads the album it asks the users service about one of them, and
  if that is missing names them all again, behind the window
  (`photos_copies::open_again`).

| Threat | Met by | Tested |
| --- | --- | --- |
| A member with all their device holds gets the original, or what a blur or a crop took away | the entry has the drawn file's keys alone, and the boxes grant that file's bundles alone; an edited photo's own files are refused at the one way in | `a_member_gets_the_drawn_picture_and_nothing_of_the_original` |
| The file itself tells more than the picture | only what draws it is copied | `a_shared_picture_says_nothing_but_the_picture` |
| A copy saved to the library alone is seen by others | no album is written; it does not go into the family library by itself | `a_member_gets_the_drawn_picture_and_nothing_of_the_original`, `an_edited_photo_goes_into_the_family_library_by_hand_alone_and_out_when_it_is_hidden` |
| A copy for the library alone goes into the family library once its original is gone | its mark, made with the copy | `from_save_to_what_the_other_member_gets` |
| A save stops half way | files first, then the record, then all entries in one change; tried again it uses what is there | `a_save_that_stops_leaves_the_album_with_all_of_it_or_none` |
| An entry tells that two albums have one photo, or its id in the library | its id is made with a key only the account has | `the_same_picture_is_one_entry_and_two_albums_cannot_tell_it_is_one_photo` |
| After an older app changes the album members cannot open its edited photos, for good | a newer app that reads it names them again, once, and never one that is hidden | `edited_photos_an_older_app_shut_out_open_again_by_themselves` |
| An older app drops what a newer one keeps with it | fields it does not know are kept | `what_a_later_version_keeps_with_a_drawn_picture_stays_and_damage_is_an_error` |

The limit that stays: from a change by an older app until a newer app of the same
person reads that album, having synced within the hour, members see the edited
photos' small pictures and cannot open them. With no newer app in use, or its
person no longer allowed to add to the album, they stay so. Nobody else's app can
put it right, and each change by the older app shuts them again. Nothing is lost,
and nobody sees more than before.

Open:

- A program (`photos.edit`, `to: album:<id>`) saves into the library's own albums
  only. What lets one add to an album other people see is to be decided first.
- A copy that is opened again is changed itself, and Save does not ask. Its earlier
  picture stays in a shared album, and the new one goes there by Add photos.
- Save names the organisation, not each person who sees the album.

# Links for people without Commonty

Someone copies a link and sends it. Whoever gets it opens it in any browser,
sees or plays what is there, and downloads one thing or all of it. No account,
no app. Within a family or a group, organisations do this (accounts.md); links
are for people outside.

It is one shared part, `core/links`, that knows nothing of files: an app says
what is shown and how its page draws it.

| For | State |
| --- | --- |
| The rules and the core, with tests | built |
| The page, and a box's part (`os/services/links`) | built; on a box once its facts have `links` |
| Files: a file, a folder; the list of one's links (`app/device/src/links.rs`) | built |
| Adding through a link (`core/links/src/inbox.rs`, `app/device/src/links/added.rs`) | built |
| Photos: a photo, one's own album, an album shared in an organisation (`app/photos/src/photos_links.rs`) | built |
| Passwords: a login or a secure note, opened once (`app/passwords/src/passwords_links.rs`) | built |
| Passwords: Sends, made here or in a Bitwarden app (`app/passwords/src/passwords_links.rs`, passwords.md) | built |
| Music: a playlist, as a list of words (`app/music/src/music_links.rs`) | built |
| Pages: a page, alone or with the pages inside (`app/pages/src/pages_linked.rs`) | built |
| Movies: a film or a season of one's own (`app/movies/src/movies_links.rs`) | built |
| Movies: a film of an organisation's library; a copy every browser plays | to do |

## How it works

1. The link is `https://<links site>/#<version><secret>`. A browser sends
   nothing after the `#`. The version is one byte and says how all the rest is
   done, a password's rounds too, so both can change later and no box is ever
   asked. The link names no member: two links do not show that they are one
   person's, and nobody can be looked up by one. From the secret it
   works out the link's **id**, which a box is told, and the **list key**, which
   never leaves the browser.
2. Making a link **copies** what is shared: the device seals each thing under a
   fresh key of its own, one after the other into **packs**, and seals a
   **list** (title, names, types, the keys) under the list key.
3. The packs of all of a member's links lie in one shared space of the
   member's (shared-content.md), spread over the boxes like everything else.
4. A **door** is a box that strangers reach through its tunnel. It holds the
   member's **index**: for each link its id, end date, password check, and what
   opens the stored chunks of its packs. What comes out is still sealed to the
   link.
5. The users Worker orders which index holds, as it does for public buckets.
   Changing or ending any link is one new index and one order. The next index
   is made only from the one that holds at the Worker, by its digest: a device
   with an old list cannot order an ended link in again. One that a door would
   not read (over 1,000 links, or 128 MiB) is never ordered.
6. A pack is written once under its number. A changed folder gets new packs and
   a new list; what nothing shows any more leaves after the order, and leaves
   a gap.

Why a copy: a link then never gives the key of a file in the library, nor lets
a stranger's request reach the personal space; and ending it takes back all it
gave. It costs the room of a second copy, which counts against the member's
storage, and an upload in the background. Pointing at the photos where they
are, as albums do, would save both, and make every box ask the Worker about
every photo.

## Decided

| Question | Choice |
| --- | --- |
| Sealing | AES-256-GCM, HKDF and PBKDF2, all of which every browser has: the page needs no library. Segments of 256 KiB open alone, so a film can be played from the middle. |
| Password | 600,000 rounds of PBKDF2-SHA256 in the browser. It is part of the list key, so a box cannot get around it, and the door sees a proof of it before it sends a byte. Argon2id is stronger against a hostile box that has the whole link too, and no browser has it. A password can be set, changed or taken off without a new link. **A short password can still be guessed** by whoever has the whole link and the sealed copy (a box that breaks the rules): the 20 tries an hour are the door's. So the app offers a password it makes, long enough that guessing is hopeless. |
| End date | Kept by the door by the Worker's clock. None unless chosen. |
| Ended, expired, never made | One answer for all. |
| A changed folder or album | The link follows it: only what is new is sealed and sent. |
| Links a member may have | 1,000. |

## When one of the member's devices goes

A stored chunk's opener carries the reader key of the links' space, which the
boxes ask for. Taking a device away moves that key, so that the lost device
reads nothing more, and with it every opener a door has stops. What is in a
door's cache goes on; the rest answers "not now".

The member's devices make the openers anew: the one that took the other away
right after it, and every device after an unlock and as soon as it reads in the
users service's record that one is gone (an asked removal may wait a day). It looks at one opener (`current`); if the key has moved, it makes
each link's parts again (`renewed`), sends them and orders the index. No chunk
is read for it, as a chunk is known by its id whatever the reader key. If no
device of the member is on, links wait until one is.

## In the app

"Copy link" makes a link, or takes the one there is to the same thing, and
copies it at once. What the person chooses is written into the account's own
storage, under `.commonty/links/`, so every device has the same links; earlier
versions of the app keep that folder and show nothing of it. The rest goes on
behind the window:

- What is to be sent is read and sealed first, and the storage is held only
  while a step is sent: 4 MiB, more while that takes under two seconds.
  A short link does not wait for a long film, and an end waits for neither.
- With more than 16 MiB to send, the link opens at once and says how many
  files are still coming. A long file goes on after a lock where it was: it is
  sealed from one stored version, which never changes, so no key ever seals
  two contents.
- What is no more to be shown leaves the link before anything new is read. A
  file that cannot be read is passed over: the rest goes on, the list of links
  names it, and it is tried again after 15 seconds, then ever later, at most
  every half hour. A link that would show nothing yet is not made.
- Until a changed file's new version is there, the one before is shown; if the
  new one cannot be read, the list of links says that it still is. For
  photos that is only ever the same photo, not another that had its name.
- The device that made the link, or last changed its options, sends it. Another
  takes over when it finds the work undone for ten minutes, and writes that
  down; the first stops at its next step.
- Before a device makes anything of a link, what it knows of it must be what the
  index in force has. If another device changed it since, it waits for that
  change. A pack it knows nothing of is left alone for a day: another device
  may just have sent it.
- A password or an end date set while a link is still being sent is ordered at
  the next step, not once all is sent. The app says "Saved" when it is ordered,
  and until then that the link opens as it did.
- "Copy link" is there only while the links site answers with its page
  and `links` in `fleet.json` is true. So nobody sends a link that opens
  nowhere.
- What was deleted leaves the link two minutes later, since another device's
  changes may arrive in halves.
- That a link ended is kept for good, without its name, address or password: a
  device that was away and changed it meanwhile does not bring it back.
- An end is ordered whether the links site answers or not. Offline, the app
  says "Ending" until it is done.
- A link past its end date is served by no box. Its sealed copy goes once the
  users service's signed time is past the date too, and past the date the index
  in force gives it: a device whose clock is ahead, or that has not heard of a
  later date, takes nothing away.
- The last index lies in the account's storage and on the site: a device that
  has neither changes nothing until one is there.

| Threat | Test |
| --- | --- |
| What was stored before, or an app of 0.14, is harmed; a link shows what is beside its folder; an end from another device or with the site down does not count; a lock leaves half a file; a device taken away stops the links | `a_link_made_in_files_opens_in_a_browser_until_it_is_ended` (`app/device/src/e2e_links.rs`) |
| A device's wrong clock, or an old copy of the settings, takes a link's files away early | `a_clock_that_is_ahead_ends_no_link` |
| A link that is still being sent stays open without the password chosen, and the app says otherwise | `what_is_chosen_while_a_link_is_still_sending_counts_at_once`; `tests/window/states/files.mjs` |
| One file that cannot be read, or that another member broke, keeps what was taken out on show | `what_cannot_be_read_is_passed_over_and_named_and_the_rest_goes_on`; for a shared album `a_shared_album_is_opened_by_who_manages_it_and_says_of_nobody_where_they_were` |
| A device that was away brings an ended link back | `an_ended_link_stays_ended_whatever_a_device_that_was_away_did` |
| Two devices that send one link take each other's files away | `two_devices_that_send_one_link_leave_each_others_files` |

## Adding

"Others may add files" lets whoever has the link give the member files. It is
off until chosen, and a password holds for adding too.

- The device makes a key pair for the link. The public half is in the sealed
  list; the private half lies in the account's storage. The page seals the name
  and the content to it with a key made for that one file. So neither a box nor
  another visitor can read what was added, and the page says that only whoever
  made the link sees it.
- The public half goes out only when the private one is on the boxes and the
  account's other devices are told of it. Until then the link is said to be
  changing, and opens as it did. So a device that is lost takes no key with it
  that something was sealed to.
- **What is added is not shown through the link.** The owner puts it in the
  shared folder if others should see it. Otherwise a link would be a place for
  anyone to hand anything to anyone.
- It waits at the door, whole files only, apart from everything else the door
  has. The next device of the member's that is awake fetches it, stores it as a
  new file under `Added by link/<the link's name>/`. A name that is taken gets
  a number.
- The door is told to drop it only when the file is on the boxes and the other
  devices are told of it. A device that is lost before that loses nothing: the
  next one takes the file from the door, after a day if the lost one had
  already told of it.
- Of the name only the last part is used, made safe. Nothing else a stranger
  sends decides where a file goes.
- A file that did not come whole, or opens with no key, is not stored. The link
  and its options say how many there were, on every device, and the door drops
  them once that is kept.
- What opens with no key is let go of only when the device knows what the
  index in force knows: the key may be another device's and still on its
  way. Until then this device leaves the file to the others.
- Whoever is refused hears why: the box lets what they still send run out, kept
  nowhere, for 15 seconds and 4 MiB at most, 16 at once.
- What came whole before the link ended is still fetched. After the end the door
  takes nothing, and begun files go.
- Until it is fetched, a file lies on that one box and nowhere else. If the
  box's disk fails before a device was awake, it is lost, and nobody can tell
  whoever sent it.

| Limit | |
| --- | --- |
| A file | 4 GiB |
| Waiting for a link | 5 GiB, 2,000 files |
| Waiting for a member | 10 GiB, 5,000 files |
| Waiting at a door | `addedGB`, 20 GB |
| Through one link, until its owner turns it on again | 20 GB, what opened to nothing counted too |
| A file that was begun and not finished | goes after 6 hours |

What waits whole is never dropped for its age.

## Photos

- A link shows each photo **as its owner sees it**, with its edits, and as a
  JPEG where it has any or is a raw file; else the file as it was added. Beside
  each go the grid's picture and the screen's, so the page draws an album at
  once, and a HEIC where the browser has none.
- **Never where it was taken.** The place is overwritten in the copy, byte for
  byte in its stead (`core/photos/core/src/whereabouts.rs`): EXIF's GPS part and
  XMP's, as a camera or a drone writes it, and the town and the country a
  program wrote beside them (XMP, IPTC). The date and the camera stay. A photo
  that still says a place after that is not given.
- **Of a film only its pictures, its sound and the day it was made are given**
  (`core/photos/core/src/film.rs`); the rest of the file is zeroes. So the track
  of places a camera writes along is gone, whoever made the camera, and so are
  places loose in the file, tags, titles, the names of its tracks, XMP, subtitles
  and the camera's name. It works for
  MP4, MOV, 3GP, WebM, MKV and AVI. Another kind, or one with subtitles among its
  pictures (MKV, AVI), is not given, and the list of links says why. A moving
  picture in a photo is treated the same.
- Not covered: what can be seen or is hidden in the picture itself, a town in a
  camera maker's own notes, and what a person typed into a title or a caption.
- Hidden and deleted photos are in no link. One that is hidden later leaves it.
- What is blurred is blurred in every size. If the edits cannot be read or
  drawn, the photo waits; it is never given without them.
- An album's link follows the album.
- **What others add waits for the person** (`app/photos/src/photos_guests.rs`).
  It comes to the link's folder in Files, as with every link. The album says how
  many wait, and the person adds each or deletes it. Until then it is not in the
  library, the album or the link, and it stays when the link ends. Added, it goes
  into the library and the album, and its file to the trash of Files. Deleted, it
  goes there too. The limits are those of Adding.
- Only a photo or a film that Photos can keep is asked about; anything else is
  only in Files. Others add to an album alone: a link to photos picked by
  themselves has no such switch. The
  folder is the link's own: one that holds something already is passed over, so
  the album asks about nothing that came another way.
- The pictures to choose by are made on the device, and the window gets those,
  never a file a stranger sent. A film shows its name only.
- Whose album a folder belongs to is kept beside the link's key (`of` in
  `adding`, `app/device/src/links/added.rs`). An app from before it leaves it out
  when it writes that record: the album then asks about nothing, and what came is
  still in Files.
- **An album shared in an organisation** has a link from whoever manages it, as
  they already say who sees it; nobody else can make one. The other members are
  not told. The person's own photos in it are shown as in their library: with
  their edits and blur, and not when hidden or deleted there, though the album
  holds them whole. Everyone else's are shown as they were added, never where
  they were taken, called by when they were taken, and without who added them.
  A blur someone else has in their own library is not known here.
- The link is one manager's. It shows nothing once the users service says that
  they no longer manage the album or are not in the organisation. A device finds
  that out at the album's next change or within 15 minutes of being awake; while
  it is not, the link goes on as it was.

| Threat | Test |
| --- | --- |
| A link tells where someone lives; shows a hidden or deleted photo, or one beside the album; shows what was blurred | `an_album_opens_for_a_stranger_as_its_owner_sees_it_and_never_says_where`, `nor_in_what_a_drone_writes` |
| A member shows others' photos to strangers without the right to, or after losing it; a link says where another member was, or who they are | `a_shared_album_is_opened_by_who_manages_it_and_says_of_nobody_where_they_were` |
| What a stranger adds is in the library, the album or the link unasked; the album acts on a file that did not come through its link; what waits is forgotten when the link ends | `what_others_add_to_an_album_waits_for_its_owner` (`app/photos/src/e2e_links.rs`); `tests/web/albums.test.mjs` |
| The place stays somewhere in the file, or all else is harmed | the tests in `whereabouts.rs` |
| A film is harmed by what is taken out, or a browser that cannot play it shows a black picture and says nothing | `cleaned` in `tests/links/page.mjs`, on the films that `what_the_links_page_is_tested_with_is_what_a_link_gives` holds to the code |
| A film has the track a camera wrote along with it, or a place loose in the file | `the_track_a_camera_writes_goes_whoever_made_the_camera` and the others in `film.rs` |

## Music

- A playlist is shown as words: each song's title, artist, album and length.
  No sound, no cover, no id, so a link never gives music away (music.md, T13).
  What is saved is a text file, `Artist - Title` a line, which Commonty's own
  playlist import and other players read.
- The link follows the playlist. Songs in Trash are not in it.
- Nor are songs of a library others share, a family's: they are not one person's
  to tell of. The person is told how many are left out, where the link is made
  and in the list of links; whoever opens it is not.

| Threat | Test |
| --- | --- |
| A link to a list gives the music, or tells of songs beside it | `a_playlist_opens_as_words_and_holds_nothing_of_the_music` |
| It tells of a family's songs, or leaves them out unsaid | `a_family_adds_plays_and_trashes_songs_and_only_an_owner_empties_trash` |

## Pages

- A page is given as its lines, each with its kind, text and looks and nothing
  else: no id, no comment, no history, no name of who wrote it. The page draws
  them as text; a link in them leads only to a web address. Beside them goes
  the page as Markdown, to save, and the files put into it.
- Pages inside it are in the link only when the person chose that, and so are
  their titles.
- A database is given as its first tab shows it: without the columns, the rows
  and the groups hidden there, in its order. With a filter this version does not
  know, the link stays as it was, and the person is told. A file made for
  oneself has all of it. A column of who made or changed a row is in no link;
  the day it was made or changed is, by UTC. A database of another page, shown
  in this one, is not in the link.
- A row's own page is a page inside. Where those were chosen, the pages of rows
  the first tab leaves out are not in the link, nor what is below them, nor the
  templates of rows.
- The link follows the page. A page that is deleted is shown to nobody.

| Threat | Test |
| --- | --- |
| A link shows a page inside that was not chosen, or a comment | the two tests named in pages.md, T13 |
| A link shows the page of a row the person hid | `a_page_of_a_row_the_first_tab_leaves_out_is_in_no_link_nor_is_what_is_below_it` |
| A link tells of a column or a row the person hid | `a_database_in_a_page_shown_outside_is_its_first_tab_no_more_and_no_less`, `a_hidden_group_is_found_by_the_name_the_window_gave_it` |
| A page's words are run by a stranger's browser | `tests/links/page.mjs`, `written` |

## Movies

- A film is given as it was added, byte for byte, called by its title and year
  and not by its file's name. Its subtitles go beside it, each a file of its
  own, so one that is added later does not send the film again.
- The page starts no film by itself, shows a picture out of the film before it
  plays and offers the subtitles by their language. TMDB's posters and words are
  not in a link: they are not the person's to give.
- Nothing of what the person did with the film is in it: not whether or how far
  it was watched, no stars, no list.
- **Not every browser plays every film.** The page says when this one has no
  such sound, as Chrome has none for AC-3, or cannot play it, and always offers
  the download. Making a copy that plays anywhere is Later.
- The link follows the film. One in Trash is shown to nobody.
- A season is its episodes in order, each called by its number and by what its
  own file calls it. The names, overviews and pictures of episodes are TMDB's
  and not in it. An episode is played with its own subtitles only, one that is
  added to the season comes into the link, and another season is another link.

| Threat | Test |
| --- | --- |
| A link tells what its owner watched, or of films beside it; gives what is TMDB's | `a_film_opens_as_it_was_added_and_tells_nothing_of_who_watched_it`, `a_season_opens_in_order_and_gives_no_other_season_and_nothing_of_tmdb` |
| A film's name, subtitles or kind are run by a stranger's browser | `tests/links/page.mjs`, `movies` |

## Passwords

A link to one login or secure note opens **once**, and not after seven days
unless the person chooses another end.

- It gives the name, the user name, the password and the websites, or the
  note's text. The rest stays out of it: what signs in as the member for good (the key to one-time codes, passkeys), a login's
  notes, hidden fields, files and older passwords.
- It gives what the entry was when the link was made. Later changes do not
  reach it, and it opens while Passwords is closed. Its address and its sealed
  copy lie in the account's storage, outside the Passwords lock, until it was
  opened, ended or is past its end. The window where the link is made says so.
- Each link is for one person: "Copy a link" makes a new one each time.
- An entry that asks for the PIN each time it is filled asks for it here too,
  in the app's own part, so no window makes such a link without. A phone asks
  in its own way.
- The page first says that it opens once, and only its button opens it. A
  browser makes up a number for its opening and gets the content again with it
  for ten minutes, should an answer be cut short. The door writes the opening
  down before it sends a byte. A door that was started again gives it to
  nobody, not to that browser either: it cannot tell how long ago it was. If an
  answer was cut short by that, the person sends a new link.
- A full door drops members with no index in force. Which of their links were
  opened stays, in a list of its own (100,000 openings), until their index is in
  force there again. If that can't be written or the list is full, the member stays.
- Such a link is ordered only once the links site has answered how often the
  member's links were opened: a door from before that was counted would give it
  to anyone.
- Eleven minutes later the first of the member's devices that is on ends the
  link, and the list of links says for 30 days when it was opened. If the person
  did not expect that, someone else had the link.
- **It is a promise an honest box keeps, not a lock.** Whoever opened it may have
  kept it, and a second door would count for itself (Later).

| Threat | Test |
| --- | --- |
| It opens twice: two at once, a restart, another browser | `a_link_made_for_one_opening_gives_what_it_holds_to_one_browser_and_no_more` |
| It opens again after a full door dropped its member | `a_link_that_was_opened_stays_so_when_a_full_door_dropped_its_member` |
| Someone at an unlocked computer sends themselves an entry that asks for the PIN each time | `app/passwords/tests/links.rs`, `a_password_opens_once_and_is_gone` |
| More than the login is given; a link to a secret stays open; its owner is not told | `a_password_opens_once_and_is_gone` (`app/passwords/tests/links.rs`) |
| Looking at the page uses it up | `tests/links/page.mjs`, `once` |

**A Send** (passwords.md, Sends) has a link of its own, with this design's key
and address, that Passwords looks after itself (`link_keep`, `links.rs`):

- It is made, changed and ended with the Send, and changed under the same
  address. The app is asked what it shows once for each change, so it opens
  while Passwords is closed. Nothing of what it was stays beside what it is.
- It opens for anyone until its last day, or 1 to 10 times in all, as chosen.
- It gives the name and the text or the file, never the Send's notes.
- Its password is set in Commonty. Its last day is changed in Passwords only.

| Threat | Test |
| --- | --- |
| The notes go out with it | `sends` and `file_sends` (`core/passwords/tests/server.rs`), `app/passwords/tests/sends.rs` |
| What it was is still there after an edit; an edit takes the password off; it opens more often than chosen, or after it was deleted | `a_send_opens_for_a_stranger_as_it_is_now_and_no_longer_than_chosen` (`app/passwords/tests/sends.rs`) |
| An app says who may open it, and the link does not keep to that | `what_a_link_does_not_do_is_refused_and_not_left_out` (`core/passwords/src/sends.rs`) |
| Its text is run by a stranger's browser | `tests/links/page.mjs`, `sent` |

## An app's part

An app says what a link shows (`Service::linked`, `app/device/src/hooks.rs`): a
title and things, each with a name, a version that names its bytes for good, and
where they are: a file in storage, made when it is sent, or read piece by piece.
The rest is `links.rs`'s. Its tests run against the door's own program with
`testing/links.rs`.

## The page

`app/links-site`, with the app's kit, fonts and table of file kinds; the box's
`commonty-links-door` hands it out. One script, no library.

- Folders and files as a list; pictures, films, sound, text, Markdown and PDFs
  open there, everything else is offered as a download. One shared thing opens
  at once.
- A film plays from any place: a service worker answers the player, and only a
  player, with the segments it asks for, opened in the browser. Where there is
  no service worker, it is read whole first.
- "Download all" is one ZIP, written as it is read: from 200 MB on straight to
  the disk where the browser can, else kept by the browser until it is whole.
- Everything shared is data to it. Names are text; a picture, a film and a PDF
  are given to the browser under a type from the page's own table, never the
  one the sender said; HTML and scripts are shown as text, an SVG is only
  downloaded.

On a poor line and a phone (`tests/links/page.mjs`, `phone`):

- `index.html` names every script, so they are fetched side by side and not
  one after another. `first.css` is all that something moving waits for; the
  kit's styles come after it. The door sends its scripts and styles packed
  (gzip) to a browser that takes that.
- The first script (`ask.js`) is under 1 KB and asks for the list while the
  others are on their way; as soon as the list is open, `ahead.js` asks for
  what is seen first of it: a text, a page's lines, a list's songs, the first
  small picture. Never of a link that opens so many times: that is its button's.
- Nobody knows how long a list is before it is here. The page asks for 64 KiB
  and the door gives what there is, so a list is one question and not two.
- The kit's letters are as many bytes as all the rest. What is shared is shown
  first in the reader's own, and changes to the kit's when they are here. What
  only a press needs (saving, adding, a password's field) comes after it too.
- The package (`app/links-site.nix`) leaves out the kit's styles that this page
  has nothing for, and comments and long names: 24 KB before the content and
  not 42, or 85 with the letters.
- A photo is shown by its small picture until the large one is here, in the
  same place. The next photo is fetched meanwhile.
- A film's picture comes first, then 256 KiB of the film, then twice as much
  each time.
- What is fetched whole before it is shown says how much of it is here, and so
  does a download, in bytes: a percent of an album stands still for minutes.
- What did not come can be tried again where it is, and what a browser cannot
  show has its download in its place.
- The browser's Back goes from a photo to its album, where it was left, and
  from a folder to the one above. The history holds the folder and the file's
  name for this, in the visitor's own browser only.

## What ending a link does, and what it cannot

A door serves only while the Worker said, at most 10 seconds ago, that the
index it holds is the current one. So 10 seconds after the order no box serves
the link. A box that was away asks before it serves again, also after a
restart; one that cannot reach the Worker serves nothing. Then the packs leave
the space, and doors drop them from their caches.

A member who is taken out of the fleet is no member to a door that has read the
names since, which it does every ten minutes: their links may go on that long.

It cannot take back:

- what someone already saw, played or downloaded, or passed on;
- the sealed copy on a box that breaks the rules and keeps it. Whoever has the
  link and that box's help can still open it.

## What a box and Cloudflare learn

- Whose links they are (a door knows it from the member's device, not from the
  link), how many, their sizes, end dates, whether there is a
  password; when and from what address one is opened, and which part is read.
  Doors keep none of the addresses.
- No name, type, title or content. A list's length is rounded to 4 KiB.
- **The page itself comes from the box, through Cloudflare.** Either could send
  a changed page that reads the secret. This is true of every web page that
  decrypts, and only an app avoids it. What we promise is that an honest box
  never gets the key, not that a hostile one could not trick a browser. So the
  tunnel's token, which is all it takes to answer in the site's name, lies on
  the fleet owner's own box and on no other (`test_links_token.py` holds it to
  one).
- Anyone who knows a member's account can ask the Worker when their links last
  changed, not what they are.

## What it costs at Cloudflare

Tunnel traffic is no Worker request, and the bytes are sent as not to be kept.
What costs is asking the users Worker:

- **The door** asks about all members with links in one question (100 to a
  question), at most once in 8 seconds, and not while nobody reads. However
  many links, readers or guesses: at most 86,400 / 8 = 10,800 a day.
- **The boxes** that give pieces ask about a member's space at most once in 10
  seconds each. A door keeps sealed chunks in a cache, so a link's bytes are
  read from the boxes about once. It counts these too and stops at 12,000 a
  day; what is cached goes on. One member's links may always have 1,200 of
  these, and more only while less than half of all are used.

For 100 links opened 100 times a day, each read for two minutes, each of
another member and three boxes, the test counts:

| | Requests a day |
| --- | --- |
| The door's questions | 10,796 |
| The boxes' | 300 |
| Together, of 100,000 free | 11% |

Each is one Worker request and one Durable Object request, with no row written.
The most it can be, whatever strangers do, is 22,800 a day for a door, with up
to 100 members' links. A second hundred members, or a second door, adds as much
again: more doors must first share one answer (Later).

A read may ask every box, as an opener names none, so in a fleet of 40 the
12,000 are 300 stretches of 10 seconds. That is enough for a cache to fill, and
too few for films much larger than it (Later).

## Threats

Tests are in `core/links/tests` (`door.rs`, `seal.rs`),
`core/links/boxes/tests/contract.rs`, and the page's in a real browser in
`tests/links/page.mjs`.

| Threat | Limit | Test |
| --- | --- | --- |
| Guessing a link | 256 random bits; 300 misses an hour for an address (an IPv6 /64); a guess costs the Worker nothing | `guessing_finds_nothing_and_ends_soon` |
| Guessing a password | 20 wrong an hour for a link, from wherever; then nobody new gets in that hour, and who was in stays | `a_password_is_asked_for_and_guesses_are_few_whoever_tries` |
| A box reads names or content | sealed twice; the inner keys are only in the link | `a_stranger_opens_a_link_and_no_box_learns_a_name_or_a_byte` |
| A box alters, swaps or cuts | each segment's place and whether it is the last are sealed in | `a_box_that_alters_moves_or_cuts_what_is_sealed_is_seen` |
| An ended link still served | the order above | `an_ended_link_stops_on_every_box_also_one_that_was_away`, `ending_a_link_ends_it_and_the_others_stay` |
| An ended link comes back from a device with an old list | the next index is made from the one that holds, by its digest | `a_device_with_an_old_list_does_not_bring_an_ended_link_back` |
| One bad index stops all of a member's links | it is read as a door reads it before it is ordered | `what_no_door_would_read_is_never_ordered` |
| All links stop when a device is taken away | openers made anew, as above | `links_go_on_when_a_device_of_the_member_is_taken_away` |
| A member who was given a link answers for it | the id is the first member's who sent it, also after a restart | `a_link_is_the_members_who_sent_it_first` |
| They send its id to a new box before its owner does | it costs the owner that one link there, and none of the others | `a_link_sent_to_a_new_box_by_someone_else_costs_its_owner_that_one_alone` |
| A box cut off from the Worker | stops within 10 s | `a_box_cut_off_from_the_worker_stops_within_ten_seconds` |
| A box with a wrong clock keeps a link past its end | the Worker's clock | `an_end_date_goes_by_the_workers_clock` |
| Used as free hosting | only members make links; there is no address of a file, only sealed parts; 100 GB a day a link, 200 GB a member, counted as it is sent | `a_link_is_no_free_hosting`, `what_was_asked_for_and_not_sent_is_not_counted` |
| Very many readers at once | 64 answers at a time, 32 for a link, 8 for an address, 400 requests in 10 s; an answer has at most 4 MiB | `very_many_readers_at_once_leave_room_for_others` |
| Filling a door's disk | only members' devices, and only what an index names: 1 MiB of index and 128 MiB of parts a member, 1,000 members; a bounded cache | `a_box_takes_only_so_much_and_only_what_an_index_names`, `the_cache_is_bounded_checks_what_it_keeps_and_spares_the_boxes`, `only_a_members_own_device_gives_a_door_anything` |
| Running the Worker out of its free day | the bounds above, and a share for each member | `one_members_readers_leave_the_boxes_to_the_others`, `a_hundred_links_opened_a_hundred_times_a_day_stay_within_the_free_limit` |
| The page runs what was uploaded | the above; and its rules (`RULES`, serving.rs) let no script run but its own files, and nothing load from elsewhere | `tests/links/page.mjs`, hostile |
| The page sends the key or a name | it asks only for its own files and for sealed parts by the id | `tests/links/page.mjs`, all along |
| Readers who are slow on purpose | what a stranger holds open is counted; a device's part of the door is its own | `strangers_who_send_slowly_keep_no_device_out` |
| What is added overwrites something, climbs out of its folder, or is seen by another visitor | a new file, the last part of a name made safe, and never in the link's list | `what_others_add_through_a_link_comes_to_a_folder_of_its_own`, `a_strangers_name_for_a_file_is_only_ever_a_name` |
| A device is lost with the only copy of what was added, or of the key to it | the door drops a file, and a link gives out a key, only once the boxes have it | `the_box_keeps_what_was_added_until_it_would_outlive_this_device`, `what_a_lost_device_had_fetched_comes_to_another`, `a_link_takes_files_only_once_its_key_would_outlive_this_device` |
| The key to what was added goes while a file still waits: another device had begun to fetch it, or more waits than is told of at once | the door says when it has more than it names, and a key goes only on an answer without | `a_links_key_stays_while_a_file_for_it_is_left_with_another_device`, `nobody_fills_a_boxs_disk_through_a_link` |
| A file that was added is altered or cut, and nobody hears of it | the link's options say how many did not arrive whole | `a_file_that_did_not_come_whole_is_told_of` |
| Two devices that fetch at once store a file twice | each keeps the other's note of what it took | `two_devices_that_fetch_at_once_take_each_file_once` |
| Another visitor or a box reads or alters what is added | sealed to the owner, each piece at its place | `what_is_added_opens_for_the_owner_of_that_link_and_nobody_else`, `what_was_added_and_altered_moved_or_cut_does_not_open` |
| A file is lost as another device's key is not here yet | it waits | `a_file_sealed_to_a_key_that_is_not_here_yet_waits_for_it` |
| Adding fills the box or the owner's storage | the limits above; and a door takes nothing more once less than 5 GB of its disk is free, whatever filled it | `nobody_fills_a_boxs_disk_through_a_link`, `only_a_link_that_says_so_takes_files_and_only_while_it_holds`, and that it stops when full in `what_others_add_through_a_link_comes_to_a_folder_of_its_own`, `a_box_whose_disk_is_nearly_full_takes_nothing_more_whatever_filled_it`, `a_door_whose_disk_is_nearly_full_says_that_there_is_no_room` |

Counts are in memory: a door that restarts starts its day again.

An older box may show an older state of a link that still holds: the sealed
list has no number a browser could check. It cannot mix two states.

## Turning it on

Nothing of this is on. In this order, and only the fleet owner can:

1. A release with this in it, on the boxes, the Workers and the apps. The door
   asks the users Worker for many lists at once (`ordered/read-many`), which the
   one of 0.49 does not answer.
2. At Cloudflare a tunnel of its own, with one route: `links.commonty.org` to
   `http://127.0.0.1:7496`. No Access login before it and no rule that caches.
3. Its token as `links-tunnel-token` in the secrets of one box, the fleet owner's
   own, and in no other's.
4. In that box's facts (`fleet/boxes/<box>.json`), every box that stores members'
   files: `"links": { "boxes": ["net:<storage key>?direct=http://<its address at
   home>:7480", ...] }`. `commonty-storage-box key` says a box's key. The
   addresses have to stay the same. With `relay=` in place of `direct=` each read
   is a request to the storage Worker.
5. Released to that box, `https://links.commonty.org/` shows the page.
6. Last, `"links": true` in `fleet/fleet.json`, and a release of the apps. Only
   then do they offer links.

Back: `"links": false` takes the offer away in new apps; links that are out open
until the facts of step 4 go. The door needs 1 GB of memory at most, 20 GB of disk
for what it reads again and up to 20 GB for what others add.

## Later

- Two doors sharing one answer of the Worker, and one count of openings, before
  there is a second. The app
  sends its index to the one hostname, `linksUrl` in `fleet.json`.
- A link that goes along when what it shows is renamed or moved. The app renames
  nothing yet; till then a renamed folder reads as emptied.
- Openers that say which box to ask first, for large fleets.
- Hiding how large the shared things are.

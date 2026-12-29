# Commonty on a TV

An app for Android TV and Google TV. A TV stands in a living room: anyone
there may pick up the remote, visitors too, and it is sold or given away with
little thought. So it is not one of the person's devices. It is a limited key
(limited-keys.md) used by proof, and gets the least that lets it play.

Status: this page is the design. What is built is said at its end.

## What a TV may open and keep

- **It opens** the films and series the person lets it have, and nothing
  else: their names, pictures, subtitles and the videos themselves. Photos
  are off until the person turns on an album for the TV, and then it opens
  the albums picked, one by one. Music comes later, off until it is turned on.
- **It never opens** mail, passwords, files, Git, settings, or anything in
  Movies that was not given to it. It holds no key of the account, so this is
  not a rule the TV follows: it has nothing that would open them.
- **It changes nothing**, but for one thing: it leaves a note of where a film
  was stopped, which the person's own devices take in. It cannot add, delete,
  share, invite, or approve another device.
- **It keeps** its own key, in the TV's keystore, and its list of titles with
  their pictures and where each was stopped on it, sealed under that key. Videos are held in memory while they
  play and never saved. There are no downloads on a TV.
- **Letting it in:** the TV shows a code; a signed-in phone or computer scans
  it, both show the same six digits, and the person presses Approve. No name
  or password is ever typed on a TV, and no PIN but its own.
- **Locking:** a TV starts open, as anyone in the room may watch. A person can
  set a PIN for it, on their phone or computer. The PIN keeps children and visitors out; it does not
  stop someone who takes the TV apart. Removing it does.
- **Removing:** from any signed-in device, under Devices. Boxes refuse the TV
  within 10 seconds. The TV, once it hears, clears itself. No key of the
  account changes, as the TV never had one. It also stops by itself after a
  year, or at once when the account ends.
- **What removing cannot take back:** what was already played or listed. A TV
  someone broke into may have copied the keys of the films it was given, and
  those open only those films, and only with a box that breaks the rules.

## How

The TV makes a key pair for signing and one for sealing. Approving it adds a
key to the person's list with service `tv`, the one action to play and the
one to leave a note, ending in 366 days at most.

A person's device writes the TV's shelf: a sealed list of its titles, and for
each video the keys of that file's own chunks
(`commonty_storage::shared::SharedFile`), sealed under a key of that shelf
alone, which the TV gets when it is let in. The key of a
generation, which opens everything, is never in it. The shelf names the
stored objects its videos are in; a box serves the TV those and no others. A
title added later reaches the TV when one of the person's devices is next
open.

A stored object may also hold pieces of other files of the person. They stay
sealed under keys the TV was never given.

A box learns that a key of this account asked for these objects, and when: no
name, no title, and no key that opens anything.

## Threats

| Threat | Met by |
| --- | --- |
| A visitor with the remote reads mail or files | the TV holds no key to them; no such request exists for it |
| A sold or stolen TV | remove it: refused within 10 seconds; it ends by itself within a year |
| A TV that was broken into asks a box for other objects | the box serves only what the shelf names, whatever the TV says |
| It asks for more, or approves another device | a limited key has no action of the account, and is never edited |
| It writes to storage | one note of its own, of a fixed most size; nothing else is taken |
| A false note from a TV | it can move where a film was stopped, only for titles on its shelf |
| A code photographed, or someone standing between | the six digits and the press on the signed-in device (accounts.md, Adding a device) |
| Approved as a full device by mistake | a TV's code is not a device's: "Add a device", in an app from before TVs too, finds nobody waiting under it |
| A box or the users Worker swaps the shelf | sealed under a key no box has, each file bound to its name; a list older than one seen is refused |
| A device long away writes to a TV removed since | the next pass is made only from the one the Worker names |
| A device that has not caught up takes films back | it gives nothing until it took in all the others wrote |
| A TV at work that no device knows of | it gets nothing until its record is on the boxes |
| Someone with the remote tries PINs | five tries, then waits of 1, 5, 15 and 60 minutes, which neither a restart nor the TV's clock shortens |
| Whoever takes the TV apart finds the PIN | it opens nothing but that TV, and the person is told to choose another than their devices' |
| Something blurred or cropped away in a photo is seen on the TV | a photo with edits goes there only as edited, drawn on the person's device, with no key of it as it was taken; one whose edits do not read stays away |
| A hidden photo, or one in Trash, in an album the TV has | it is on no TV's list |
| Where a photo was taken, or what was written to it | the TV is not told |
| An old request sent again | a proof is for one box and one request, once (limited-keys.md) |

Each gets its test with the part that meets it.

## Letting it in

`commonty_storage::adding::tv`: the exchange of accounts.md, Adding a device,
its commitment and its six digits, with another ending. What both sides post
under is made from the TV's code for TVs alone. Nothing is added to the
account; the TV gets one letter, sealed to its key and bound to the request
the person saw, and only once there were digits to compare. The letter says
whose TV it is, where the boxes are and what opens its shelf
(`app/device/src/tvs.rs`).

It is done under Settings, Account, Add a device: the code of a TV is typed or
scanned where a new device's is, and the screen says before the press that
anyone at the TV can play all films and series. A TV that was let in is listed
there under TVs, apart from the devices, and removed there.

The person's devices keep a record of each TV in the person's own storage. A
TV gets nothing until that record is on the boxes: so there is never one at
work that no other device could remove.

## The shelf

`commonty_storage::shelf` seals it, `commonty_movies_store::tv` says what of
Movies is on it. An item is a picture, a subtitle or one video's chunk keys,
named by a keyed hash of what it holds: it never changes, and none can stand in
another's place. The list names the items and is the one file written over. It
carries a number, and the TV takes none lower than it has seen. Sizes are
padded as a chunk's are.

The list holds what a TV draws and plays: titles, years, descriptions, seasons,
tracks, where a film was stopped. Not a file's own name, a rating, a device's
name, or anything of a title in Trash or not given. A video that is not on the
boxes yet waits, and holds up no other.

## Writing it

`commonty_storage_net::tv_give`, on any of the person's devices. It puts the
items first, then orders the pass, then puts the list: so the TV never shows a
title it cannot play, and one taken back stops first. Where nothing changed it
writes nothing; a box that was away is brought up to date the next time.

The next pass is made from the one the users Worker names now, read from a box
and held to the Worker's hash, never from what the device remembers. So a
device that was away for a month cannot bring back a TV that was removed: it
finds the removal, or no pass it may go on from. Removing is made from the TV's
first pass and the Worker's number alone, and needs no box to answer. Where
the Worker does not answer, the TV is not removed and the person is told.

The app does this after a sync, behind it (`app/device/src/tvs.rs`, with each
app's part from its own crate: `tv_part` in `hooks.rs`), and only where the
apps' files, the boxes or what the TV was given changed. All apps' parts go in
one list: where one cannot be made now, the TV keeps the list it has. A device
gives nothing by a view of the library that is more than 10 minutes old, or
with titles it could not read: it would take back what another device gave.
The library is held for one title at a time and never while a box is asked, so
nothing a person does waits.

What it deletes is only what it made for that TV: a pass once the Worker has
ordered a later one and the box holds that; an item the list before named and
the new one does not, once the box holds the new one; the whole shelf once the
Worker has the TV as removed. An item no list names yet stays, as it may be
another device's whose list is on its way.

## On the TV

`commonty_storage_net::tv_watch` is all a TV reads by: its list, the items the
list names and its films, with what its letter gave it. It asks every box for
the list at once and takes the newest, never one older than it has seen; a box
that does not answer holds it up for a second at most once another has. An
item is taken from whichever box has it whole. A film is read by range from
its chunks, each opened with its own key, a few held in memory and read ahead
(`film.rs`, which a box converting a film uses too).

The TV's key pair is made on it and kept by its keystore, under a key of its
own that works with no person there: a TV has no screen lock, and a phone's
key store refuses to go without one (`AndroidStore::for_tv`). Beside it on the
disk are the letter, sealed to that key, and the list and its pictures, sealed
under the shelf's. What plays a film is asked for each time and not kept. With
no network a TV that was let in shows its titles as they were.

What the TV shows while it is let in, and what it does then, is
`app/device/src/on_tv.rs`. A code is changed before the users service's
mailbox forgets it. Whatever of this does not read, or is refused by the
exchange, ends in a new code: a TV keeps nothing that letting it in again does
not bring back.

Its page is `app/web/tv.html`, apart from the phone's and the computer's. On a
TV, as the system says it is one (`leanback`), the app opens that page and
nothing else (`app/tauri/src/tv.rs`): the page has one command, for what is
shown, the titles and a subtitle's text, and one address, for a picture or a
part of a film that the list holds now (`app/device/src/tv_page.rs`, and for
each app its own part: `movies_on_tv.rs`, `photos_on_tv.rs`). It
is never told the name of the item with a film's keys. A TV that is cleared
answers neither, in the middle of a film too.

All of it goes by a remote: the arrows, OK and Back. What has the focus is
always marked, whole and away from the edge that a TV may cut off. The titles
stand in lines of seven, so that down goes through a large library quickly. In
a film OK pauses, left and right go ten seconds back and on and further while
held, down opens the subtitles, Back ends it.

A TV plays the films its engine can play as they are stored (MP4 in H.264 and
what else that TV has). It is let into no converting, so for any other film it
says so, and the person casts that one from a phone or computer (casting.md).

Where a film was stopped is the one thing a TV leaves (`OnTv::write_note`):
which file, how far, and when, for the 300 last played, sealed under the
shelf's key. It is kept on the TV at once, and brought to every box that
answers as a film is paused or closed, every two minutes while it plays, and as
the TV goes to its home screen; one that reached no box goes with a later step.
After a sync a person's device takes it in (`app/movies/src/movies_tv.rs`), and
their other devices have it from there. The TV is not believed further than it
must be: a title it was not given is passed by, as is a time still to come,
which would win over every later place; the film's length, whether it was seen
and the TV's name are the person's own record of them; and an older place never
moves a later one.

### The PIN

It is set, changed and taken away under Settings, Account, TVs, on any of the
person's devices: so it is never set by whoever holds the remote, and one that
was forgotten is set anew there. The TV has it with its next list, within
minutes, and locks as it hears.

What the TV gets is not the PIN but what checks it (Argon2id, 32 MiB, three
passes, a salt for each PIN set: `app/device/src/tv_lock.rs`). The TV is asked
for it whenever the app starts, once it was left for the TV's home screen or
the TV was switched off, and after half an hour with no key pressed and no film
playing. While it is locked the app itself, not its page, gives no title,
picture, subtitle or part of a film, takes no note, and does not say whose TV
it is (`app/device/src/on_tv.rs`). It still fetches a newer list, and hears of
its removal.

A try is counted on the TV's disk before it is looked at. The wait after too
many is measured while the app runs and starts over with it. A list without a
word on the PIN does not read, so no older app takes a PIN away by leaving it
out. The list is sealed under a key the TV itself has: the PIN is no
encryption, and six digits would not stand against a computer. It is for the
living room.

The app updates itself on a TV as on a phone (app.md, Getting it and updating):
the same signed release, checked in the same way, and the system's installer
asks. It is not asked while a film is open.

A box says that a TV was removed only when the pass the users Worker names is
one that lets nothing in, and in no other case: not when the Worker is silent,
nor when the box lacks the newest pass. On that word, and while no other box
still serves it, the TV clears itself. A box that lies can so make a TV forget
its list, and the person lets it in again; it gains nothing. A TV let in again
makes a new key first.

### Photos

A TV has none until the person turns on an album for it, under Settings,
Account, TVs, Change. Only their own albums are offered, not those others
share with them. An album turned on is given as it is from then on: a photo put
into it later reaches the TV too, and one taken out, hidden or put in Trash
leaves it.

What the TV gets (`commonty_photos_store::tv`) is an item for each small
picture, and one for each album with the chunk keys of its photos' files. A
photo as it was taken is not copied: its keys open the screen picture the
person keeps of it, 2560 px at most, and never the original. One with edits is
drawn on the person's device, small and whole, and goes as items of its own;
its unedited pictures and their keys are never named. A video is played from
its original, by ranges, as a film is; one with edits stays away. A photo this
cannot be done for now waits, and holds up no other.

The list says when a photo was taken, its size, and how long a video is. Not
its place, its caption, its file's name, its camera, or who is on it. The small
pictures a TV has shown are kept on it, sealed; whole ones are not.

On its page Films and Photos stand above, once the TV has both. An album opens
as a grid, a photo over the whole glass, left and right to the next, and Back
to where it was. A video the TV cannot play says so.

## The pass

What a box goes by (`commonty_accounts_limited::tv`, `commonty-storage-net`'s
`tv.rs`). It holds the TV's key, by proof and under no telling name, and the
stored objects its videos are in. The person's devices write each next one to
`tv/<the TV's key>/pass/<number>-<its hash>` in their space on each box, then order it at
the users Worker as any key list. A box serves the TV:

- the files of its own shelf (`tv/<key>/shelf/`), sealed to it, to read;
- the pieces and stripe records of the objects named, to read;
- its note (`tv/<key>/note`, 64 KiB, one file written over).

It asks the Worker which pass counts at most every 5 seconds while the TV
plays, and goes by no word 10 seconds old. So a removal counts at a box it
never reached, a short silence of the Worker stops no film, and a longer one
does. To the transport a TV is a kind of its own: it may send storage requests
and is let into no other protocol (the feed, converting, computers, games),
those added later with it.

Tests: `core/storage/net/tests/tv.rs`, `core/storage/net/tests/tv_give.rs`,
`core/accounts/limited/tests/tv.rs`,
`core/storage/store/tests/adding_tv.rs`, `core/storage/store/tests/shelf.rs`,
`core/movies/store/tests/tv.rs`, `core/photos/store/tests/tv.rs`,
`app/movies/src/e2e_tv.rs`, `app/photos/src/e2e_tv.rs`,
`tests/window/tv.mjs` (its page in a real browser, by a remote's keys),
`commonty-app --tv-test` (`app/tauri/src/tvtest.rs`: in the real window, a TV
refuses every other command of the app). The app starts on
an Android TV emulator in `android-tv-vm` (`tests/android/tv.sh`), a run started by hand (ci.md).

## Built

- The box's side: the pass, and serving a TV by it.
- Letting a TV in, listing and removing it, in the app on phone and computer.
- The shelf of a person's own Movies, made, and brought to the boxes after a
  sync, with the pass.
- What a TV reads by, from its letter to a film's bytes; its code, its letter
  and what it keeps.
- The TV's screens: the code and the digits, the films and series, a title, the
  player with subtitles; and its place among a TV's apps.
- Where a film was stopped, kept on the TV and known on the other devices.
- The app updating itself.
- The PIN.
- Photos: the albums turned on for it.

Not yet, and needed before it is offered to people: a run on a real TV, an
update on one with it. A TV whose Android is 32-bit takes a package of its own
(`android-tv-apk`, app/android.nix), built once a day and for each release,
signed with a release, and offered on no page yet. And later: films a TV cannot play as they
are stored; choosing single
titles for a TV (it gets all); Music; telling a TV of a box added later; a film stored
before files had chunk keys of their own, which waits; reaching a box through a relay.

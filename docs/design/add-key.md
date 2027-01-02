# Add key: photos go up while the phone is locked

Built, and not yet tried on a person's phone. Read twice by a second reader on 2026-12-26, who agreed to it;
what that changed is in the text, and the answers are at the end.

Asked for by David, 2026-12-26: new photos on a phone go up by themselves,
also while Commonty is locked. The phone may then only seal and add; the
library stays closed, and an unlock files the photos in.

## Why it needs a key

A phone's device key is sealed by the phone and opens only for the person
([accounts.md](accounts.md)). A box answers that key, the account's other
devices and the recovery key, and nobody else. So a locked phone can reach
no box: a save made while locked is sealed to the account's inbox key and
waits on the phone itself (`core/storage/store/src/inbox.rs`).

The add key is a second, much weaker key. It may put sealed files down at the
account's boxes, in a place of its own, and do nothing else.

## The parts

| Part | What it is | Where |
| --- | --- | --- |
| Add key | an Ed25519 key pair, made by the phone while unlocked | the phone, under a Keystore key that works after the first unlock since a restart |
| Grant | the add key's public half, what it may do and until when, signed by the phone's device key | the account's space on each box, `adders/<add key>` |
| Drop | the sealed files one add key put down | the account's space on some boxes, `drops/<add key>/<item>/<part>` |
| Inbox key | the public half of the account's current inbox key, as today | the phone |

The grant names: the account's storage name, the device, the add key, the
account's generation, its number, when it ends (30 days on), and how much its
drop may hold at once: 20 GiB and 20,000 parts, and never more than half of
what the account had free when it was signed, so the account's own saves keep
room. That half is of all the account's phones together: a box adds up
everything under `drops/` in the space, whoever put it there, and takes no
more once it reaches the smallest half any grant still good names. The phone
signs a new one at an unlock when the last is a day old.

One device has one grant: the one with the highest number counts, whatever any
clock says. Before it signs, the phone, unlocked, asks the boxes for its last
grant and takes one more than the highest it finds or remembers. A box keeps
the highest number it has seen of each device and takes no lower one.

This is not a limited key ([limited-keys.md](limited-keys.md)). Those let a
program act for a person, are listed for the person to stop, and need the
users Worker asked within 10 seconds. An add key is the phone itself with less
in its hands. It hangs on the account's chain, which each box already holds,
and ends with the device.

## What a box lets it do

A new role, `Adder`, beside Owner, Peer, Checker and Stranger
(`core/storage/net/src/server.rs`). A key is an adder of a space only while
all of this is true, looked at again for every request:

1. the space holds a grant for that key, and it has not ended;
2. the device that signed the grant is in the newest account link the box
   holds, and the account is a current member's;
3. the grant's generation is the account's newest;
4. no grant of that device with a higher number is known to the box.

| An adder asks | Answer |
| --- | --- |
| put `drops/<its own key>/<item>/<part>`, not there yet | taken, within the grant's limits and while the box is under its 90 % fill limit: the rest is for the account's own saves and for repair |
| the same again, same bytes | "held", and nothing is written |
| the same name, other bytes | refused: a part is never changed |
| "is this part whole", with the part's length and hash | yes or no |
| anything else: get, list, delete, another key's drop, records, the account | refused, as a stranger's is |

An owner's device lists, reads and deletes drops as it does all else in its
space.

Boxes do not repair drops or copy them to each other, so whatever empties a
box has to know of them:

- Emptying a box, or taking one out of the account (`Client::drain`), first
  files in what its drops hold. It is not done, and does not say it is, while
  a drop is left there that no other box holds whole.
- A pass that cleans up counts names under `drops/` and `adders/` as in use. A
  pass that meets a name it does not know leaves it and says so.
- A box that is lost takes its copies with it. The item is then read from the
  others, or sent again by the phone.

The first test written is of today's code: a space with drops in it goes
through every pass there is (sync, cleanup, drain, repair, removal of an
account), and the test says which of them leave the drops, take them, or call
a box empty that is not. Those are mended before any box takes a drop.

The relay on a box ([transport.md](transport.md)) lets an adder in by the
grant and the account's chain, as it lets a device in by the chain, and closes
the connection when either stops being good. Through the Cloudflare relay an
adder sends nothing: its budget is for urgent frames.

## How a photo is sealed

- Each item gets a random name and a random 32 byte content key, both used
  once.
- The file is cut into parts of 4 MiB. Each is padded (Padmé, as elsewhere)
  and sealed with XChaCha20-Poly1305 under the content key. The item's name,
  the part's number and whether it is the last are bound into it, so parts
  cannot be swapped, left out or moved to another item.
- A last part, the header, holds the content key, the file's name, kind,
  folder, time, length and SHA-256, and the hash of every part. It is sealed
  to the inbox key and signed by the add key.
- The header goes last. An item without one is not finished, and nobody files
  it in.
- The file's bytes are fixed at the start: the phone reads the file through
  once and writes down each part's SHA-256 before it seals the first. Every
  later run checks a part against that before sealing it. If one differs, or
  the file's length does, the file has changed: the item is given up, and the
  file begins again as a new item with a new name and a new content key. So
  one key never seals two contents as the same part.
- The parts of an item given up have no header. Its own phone, unlocked, puts
  the item on the list as given up and clears them. Any other device of the
  account clears parts with no header, at the next look when a box was away,
  once every box of the account has answered, none has the header, and the last grant of their add key ended two
  days ago: no box takes more of them then.
- A large file that was cut off goes on across unlocks: with eight parts or
  more at a box it stays as it is while the grant holds, and the next run goes
  on. It does so only while it gets further: no run since found the boxes
  without room for it, a box took some of it within the last week, and its rest
  fits the grant and the disks of two of its boxes. Any other, and one with
  fewer parts, is given up, and the unlocked phone sends it from its beginning.
  The backup's page names a large one given up, and why, until it is in Photos.
  One the boxes had no room for is not begun again while locked for a week.
- A locked phone does not begin a file larger than its grant lets it put down.
  One the boxes turn out to have no room for holds back no other: a run tries
  it last.

Each part goes to three boxes, in different homes where there are that many,
or to all the account can use when they are fewer. While unlocked the phone
writes down which boxes, with their keys and addresses.

The phone keeps the content key, under the same Keystore key, so a large video
goes on where it stopped. It is wiped when the whole item, header included, is
at all of those boxes, or at two of them for a day. From there the phone itself
cannot open the item. With only one box to use, one copy is all there is: the
content key stays on the phone until the item is filed in, and a second box
that comes along gets the item too.

## Filing in

Any unlocked device of the account does it, not only the phone: a computer at
home may have the photos in the library before the phone is next opened.

1. It syncs, then lists the drops. A header counts only if the add key in its place signed
   it, and a device now in the account signed that key's grant.
2. It reads every part, checks each against the header and the whole file
   against its SHA-256.
3. Right before adding, it syncs again and looks at the list of items filed in
   (step 5). It may have read the drop long before, and another device may
   have filed the item, and the person deleted the photo, since. An item on
   the list is not added. Else it adds the file as any other. The photo's id
   is made from the add key and the item's name, so two devices filing the
   same item at once make one photo. A file whose bytes the library already
   has gets no second entry.
4. It waits until the file is stored as safely as every other file is, and
   reads the file back from there.
5. It writes the item's name, as filed in, into a list kept in the account's storage, one
   for each add key. The library itself forgets a photo deleted for good, so
   without this list a box could bring one back.
6. Only then does it delete the drop. An item on the list is never filed in
   again. A list goes a year after its add key's last grant ended. An item
   that turns up after that is not filed into the library, as nothing says any
   more whether it was: it goes into a plain folder, "From phone, found
   Dec 23", and is never ignored.

A stop between any two steps leaves the drop, and the same id makes doing it
again harmless. An item that cannot be read stays where it is and holds back
no other.

The phone goes by the library, not by the drop. "Sent" means at the boxes;
"in Photos" means that an unlocked device filed it. A phone just unlocked
asks, for each item it sent, the list of items filed in, and then the drops:

- on the list: done, for good. Whether the photo is still in the library does
  not matter: the person may have deleted it.
- not on the list, its drop there and whole: it waits to be filed in.
- not on the list, and for a week no box has had it whole (gone, damaged, or
  partly cleared): the upload was lost, and the file is sent again as a new
  item.

Before a file is sent again the old item's name goes on the list, marked
"given up". Else a lost copy that comes back later could bring back a photo
deleted for good. In this order, so that a stop loses nothing: the phone
writes down that the file is to be sent again; it puts the name on the list
and syncs; it reads the list once more, and sends only if no device wrote
meanwhile that it filed the old item in; then it sends. An item on the list as
given up is cleared like one filed in.

"Free up space" never counts a drop.

## When something changes

- **The device is removed.** The new account link drops it, so its grant is
  void at each box as soon as that box has the link. What it had put down is
  not trusted to be photos: it goes into the plain folder "From phone, removed
  Dec 23" with the device's other files (storage.md, Keys), never into the
  library.
- **The account gets a new generation.** Grants of the one before are void:
  a removed device holds the old inbox secret, so nothing more may be sealed
  to it. The phone keeps its new photos until the next unlock, which makes a
  new grant. What waits in a drop is still filed in, since devices hold older
  generations' keys.
- **The grant ends.** A phone not unlocked for 30 days stops sending. Its drop
  stays until a device files it in. No box deletes a drop by itself.
- **The drop is full, or no box has room.** The phone keeps the photos and goes
  on after the next filing in. Nothing is asked of the person.
- **Older boxes and apps.** An older box answers an adder as a stranger, with
  no, and the phone waits for an unlock as it does today. An older app never
  reads `drops/` or `adders/`, and does not delete them.

## On Android

- A job of Android's own scheduler starts when the gallery changes, or when
  Wi-Fi or charging comes back, by the person's settings. No library is added.
  It waits too while the battery saver is on and the phone does not charge, and
  while the battery is low (`app/android`, `PhotosJob.kt`).
- It runs in a process of its own, which has no window and no device: what the
  app holds while it is unlocked is never in that process's memory.
- Android forgets a job that watches the gallery at a restart. One that is kept
  over it, every four hours, and the phone's own word that it has started, set
  it up again.
- What it may send is one record, written in one write: Wi-Fi only, charging
  only, and the folders the person has chosen, by name. A folder that is not on
  it is not sent from, whatever else is known of it; the camera's own is one of
  the list and is turned off as any other. No record, nothing is sent.
- When the person sets the backup otherwise, the old record goes first, then
  the setting is written, then the new record, and the jobs are planned again.
  Only then is it saved. A crash in between leaves no record. When the old one
  can't be taken away, the Keystore key goes in its place; when that can't
  either, the setting is not changed and the person is told.
- A run reads the record again before each part of a file, and ends when it is
  another one. Of a file cut off like this no device files anything in. One part
  that is on its way in that moment can still arrive.
- Many files at once, as at the first backup, go as a transfer the person began
  (Android 14 and later): planned while the app is on the screen, with a
  notification, and not held to ten minutes. It does not wait a random time, so
  it takes no photo of the last hour; those go with the job that does.
- That job waits a random time of up to an hour before it sends, so a box does
  not see to the minute when a photo was taken. It takes no photo from after it
  was planned: when it was held up, by Wi-Fi or by Android, those wait a random
  time of their own. One dated in the future goes as one of today. While the
  phone is unlocked photos go up at once.
- When the unlocked phone's own backup wants to begin, a run ends at its next
  part and lets it.
- When this device is no longer the account's, or is set up anew, the records,
  the Keystore key and the jobs go. The grant at the boxes ends by itself; with
  the key gone nothing on the phone can use it. Nor is anything made anew
  before the app locks.
- Android gives a job about 10 minutes at a time and may put it off for hours
  on a phone lying still. After "Force stop" nothing runs until the app is
  opened, and after a restart nothing until the phone is first unlocked.
- The record of what was sent names no file: it is a list of hashes of path,
  size and time, under a random key of its own. It keeps files deleted since
  too. Android can bring one back out of its trash, and its photo may have been
  deleted for good: without the list it would be sent as new.
- The job reads the settings, the record of what was sent, the grant and the
  boxes' addresses. Those are sealed with a random key, and that key with the
  Keystore key above, which would take minutes for the records themselves. A
  file on its way has a record of its own. When the Keystore has lost its key
  the next unlock begins anew; when it only does not answer, nothing is sent,
  as what was sent before is then not known. The job has
  no way to the device key, the catalog or any file of the account.

## On an iPhone

The same records, rules and key that can only add (`app/photos/src/photos_locked.rs`).
What differs (`app/photos/src/photos_iphone.rs`, `app/ios/Sources/Job.swift`):

- **When.** iOS has no job that a new photo starts. Commonty asks for a
  background task (`BGProcessingTask`) at each look while unlocked, and each run
  asks for the next: after four hours, or after one when something was left. iOS
  decides when it starts, mostly at night while the phone charges, and ends it
  when it likes. After the person closes the app from the list of open apps, iOS
  starts none until it is opened.
- **No random wait.** A run takes no photo of the last hour, as Android's
  transfer of many files does: a box does not see to the minute when one was taken.
- **In the app's own process.** iOS has no other for it. The app is locked by
  then, its keys gone, and the run is given the app's folder and nothing else.
- **Its key** is a second one of the Secure Enclave, which needs nobody there and
  works once the phone was unlocked after a restart. What the Enclave gave of it
  is a file, in the folder that goes into no backup; removed, nothing opens the records.
- **A copy.** iOS gives a photo's file only as a copy. One at a time lies in the
  app's temporary folder while it is sent, and goes with the run's end.
- **Settings.** Low Power Mode counts as the battery saver. An iPhone does not
  tell Wi-Fi from a cable; a hotspot and Low Data Mode count as not Wi-Fi.
- **Not Apple's upload extension** (iOS 26.1). There iOS sends the photo's file
  to the server itself, and gives no way to seal it first.

Not tested: when iOS starts it, a night on a charger, and the Enclave's key. A
simulator has none of them.

## Threats

| Threat | Met by | What is left |
| --- | --- | --- |
| A stolen phone, unlocked once since its restart, its Keystore broken | the add key reads, lists and deletes nothing; content keys are wiped once sent | junk in a drop, up to the grant's limit and never the account's last room, until the device is removed. The thief learns the storage name, the boxes' and relays' addresses, the account's chain with its devices' public keys, the names of the chosen folders, and name, size, time and SHA-256 of each file that waits to be filed in. Of one sent before they can only test a guess: this path, size and time, was it sent. A file that only one box has can be opened, as the phone keeps its content key for a second one. Code that runs as the app can also put back an older choice of folders and networks |
| A box makes up a photo | the header is signed by the add key, the grant by the device | none |
| A box drops, swaps or changes parts | hashes in the signed header; three boxes; the phone sends again what never reached the library | a late photo |
| A box brings back an item filed in before | its name is on the list of items filed in, also after the photo was deleted for good | none |
| A removed device reads what others send | only its own generation's inbox key; adders of an old generation are refused | drops made before the removal, only with a box that breaks the rules |
| An adder used against another account | the grant names the storage name; the role holds in that space only | none |
| An adder fills a box or the account | its limit, half of what was free, and the box's fill limit | 20 GiB a device at most, counted as the account's own use |
| An old grant shown again | the number, which only grows | none |
| A request caught and sent again | requests are signed for one box and taken once, as today; a part never changes | none |
| What boxes learn | names are random, sizes padded | which account's phone sends, when, how many files and roughly how large. The random wait hides the minute, not the day |

## How it will be built, once agreed

Each its own pull request, in this order:

1. The rule: a pure function from grant, account link, request and time to yes
   or no, with its tests and a proof beside the other box rules.
2. The boxes: the role, the limits, the relay.
3. Devices: the grant, sealing, and filing in with its crash tests.
4. The phone: the job and its Keystore key, on the emulator.

Tests that must fail on code without the rule: every operation as an adder on
every name outside its drop; a removed device's add key on a box that has the
link; an old generation's grant; a changed part; a header signed by another
key; two devices filing one item at once; a device that read a drop, then
another filed it, then the photo deleted for good; a stop after each step of
Filing in; a file changed between two runs; an old grant shown again with the
phone's clock set forward and back; an item from a key a year old; a box
emptied with a drop on it; a large video sent in ten runs; two phones filling
the account's half together; an item with a damaged or missing part, sent
again after a week and not before; and an old copy that comes back after its
file was sent again and the photo deleted for good.

## Answered by the second reader

1. The account's chain is the right thing to hang it on, not a limited key.
2. Filing in needs, besides what is stored and read back, the list of items
   filed in, asked right before adding and before sending again.
3. No set times for sending: a random wait of up to an hour is enough.
4. Half of what was free counts all the account's phones together; an upload
   that is damaged or partly cleared is sent again after a week; and before
   that its old name goes on the list of items filed in.

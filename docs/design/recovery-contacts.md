# Recovery contacts: the design, checked against the code

The spec is accounts.md, "Recovery contacts: the spec". This is how it is built on what is here, what
it costs, and where the spec cannot hold as it is written. Written 2027-01-01. It ships
behind a switch that is off (`CONTACTS` at the users Worker); "On the device" below says what is built.

## Where the spec can't hold as written

The spec makes a contact space "as an album is". Three parts of an album don't fit, and each has a
nearest that keeps what the spec promises:

1. **One entry per thing in one list does not fit.** An album's list (`core/accounts/keys` content.rs)
   is one sealed file of at most 16 MiB, made anew at every change. It has room for about 3,600 entries
   of 4,600 bytes. 100,000 photos are 414 to 836 MB in that form (measured, below).
   *Nearest*: the entries lie in **pages** of 500 things, each under a key of its own, with one small
   list of pages (the root). 98 to 118 MB for the same photos, and taking one out writes one page and the root.
2. **An album's newest key opens the older ones** (its chain). A contact's key must not: it could open an
   older list that still names what was hidden since, if any box had kept it.
   *Nearest*: a contact space has **no chain**. A new key opens the newest root and nothing before it.
3. **A contact can't be a member of the space.** A member of a key set gets its key at once; here nobody
   may have it until the wait is over. So there is no key set (MLS) in it, and the three parts make the key.

And the Worker does not hold the list of what may be read. An album's list there (`content/refs`) is one
row of at most 65,536 bundles, 2 MB at the most in a Durable Object, and each box asks the Worker about
each bundle it is asked for, out of a fleet's 100,000 free requests a day. 450 GB of photos are about
28,000 bundles before any video. *Nearest*: the owner's device signs the list and the boxes keep it, page by
page. It is also the safer place: Cloudflare can then not add a bundle to it.

Two things the spec doesn't say, which follow from it:

- **An old app can hide a photo without closing it here.** An app from before this knows no contact space
  and can never put a thing in one, as the spec asks; but what it hides stays in until a newer app of the
  person's next looks. The page says so while an old app is among the devices.
- **Losing more than a minority of the boxes' shares for good loses the contact's way in**, if no device
  of the person is there to share them out again. While one is, it does so by itself.

## The parts of the key

For each app that is in, the space key is `derive_key(context, c ‖ w ‖ b)` (BLAKE3): three random
32-byte parts, all needed, each new at every change of key. What one holder has says nothing about the key.

| Part | Where it lies | Who can take it, and when |
|---|---|---|
| `c`, the contact's | sealed (`crypto_box`) to a key only the contact's devices hold, kept beside the root on the boxes | the contact, with the boxes' answer |
| `w`, the Worker's | the users Worker, one row for an account and app | the contact, once the log says open by its time |
| `b`, the boxes' | split by `frost-core`'s `keys::split`: a majority of the boxes is needed, a minority learns nothing | each box gives its share once the log says open **and** its own count of the wait is over |
| the key itself | the person's own space, for their devices | the person's devices only |

- The personal space's key, and the recovery key, have no part in any of this.
- With one box the boxes' part is not split: that box holds it whole. The page says what that means.
- The Worker and all the boxes together lack `c`. The contact and the Worker lack `b`. The contact and the
  boxes lack `w`. All three together can open it: the spec's stated cost.
- **A change of key**: new `c`, `w`, `b`, a new root under the new key; then the old ones go. It is *done*
  when the Worker holds the new `w` and so few boxes still have an old share that they are no majority
  (for `n` boxes and majority `t`, at least `n − t + 1` took the new one). Only then does an app say done.
  The device goes on until every box has it: against a bad Worker, each bad box that says it took the
  new share and kept the old asks for one more good one (proofs/model, `too_few_took`).
  Hiding, taking out, an app's switch, a device removed, a new recovery key and closing each change it.
  Many things hidden at once are one change. Adding a thing changes no key.
- A box that is the person's no more keeps its old share until the naming ends. When such boxes could be a
  majority of an older key, the page says so instead of done: the Worker's new part closes it, and ending the
  naming takes the share away too.
- Two of the person's devices at it at once: what the Worker and the boxes hold is looked at each time, and
  the one that finds another's there goes past it with a new key. So a device takes in what the others
  wrote before it keeps a space.
- A Durable Object's storage can be wound back 30 days by Cloudflare, so an old `w` is out of Cloudflare's
  own reach only after that. Alone it opens nothing.

**The library.** `frost-core` and `frost-ed25519` 3.0 (Zcash Foundation, MIT or Apache-2.0). NCC Group
audited them at 0.6.0 (report of 2023-10-20); `split`, `reconstruct` and share checking were in its scope,
its findings on them were mended and looked at again. Releases since are not audited as a whole. Only its
dealing and joining are used, never its signatures, and behind one file of ours. `vsss-rs` says of itself
that its audit isn't finished; `blahaj` names none. Measured: 30 boxes, 16 needed: split 1.6 ms, joined
0.3 ms; 200 boxes, 101 needed: split 12 ms, checked 383 ms, joined 4 ms.

## The space

- A **page** is an ordinary file of the person's own, so chunks, pieces, repair and room are storage's and
  nothing new. It holds up to 500 entries: for each thing its app's few facts and, for each of its
  files, what `shared_file` gives (each chunk's key and place). A stripe's record is written once a page,
  not once a chunk, which is most of what is saved.
- The **root** is such a file too, and names the pages. The **door** is the root's own entry sealed under
  the space key: a few KB, kept by each box beside its share. It is all that the space key opens.
- **What may be read**: a list of bundles for each page, by its hash, and one record signed by the person's
  device naming the lists in force. A box reads for a contact only what those name.
- A bundle also holds other things' sealed chunks. A contact could fetch those bytes and can't open them:
  the same as an album's reader today. For the same reason the boxes still give a contact who read a page before
  a thing was hidden a small file of it, as long as something else in its bundle is in: he had its key by then, and
  could have saved it. His app reads the list anew before each copy, and at least once a minute; a changed one
  need not. A new list never has the key.
- Grid pictures are packed by month, hidden ones among them, so a pack is never pointed at. The contact's app
  makes its small pictures from the screen size. An album keeps copies instead, which here would be a copy.

Measured with `commonty_storage::shared::encode` and made-up entries (100,000 photos; four chunks of
original, two smaller sizes), release build, 4 cores:

| Boxes' ratio | as an album's entries | in pages | made and sealed | opened |
|---|---|---|---|---|
| 2+1 | 414 MB | 98 MB in 200 pages | 0.59 s | 0.08 s |
| 4+2 | 572 MB | 106 MB | 0.64 s | 0.09 s |
| 8+3 | 836 MB | 118 MB | 0.72 s | 0.10 s |

Taking one thing out seals one page (about 0.5 MB) and the root. The time to read the keys out of
the person's own catalogue and to upload isn't in these numbers.

## The steps in the log

A file of its own beside `closing.rs`, with a running number for each account, so no old step counts
twice. The log is public to whoever asks, so it never says **who** the contact is: it holds a one-off key
and a salted hash of the contact's account.

| Step | Signed by | Counts when |
|---|---|---|
| name (key, hash, wait of 14, 30, 60 or 90 days) | a device that may grant | a week later |
| accept (the contact's own new key) | the key in the naming | always, once |
| end | any device, or the recovery key | at once |
| ask | the contact's key | the week is over, and no "no" is newer than the wait |
| no | any device, or the recovery key | at once; the next ask waits the whole wait |
| open now | a device that may grant | at once |
| take | the contact's key | the log's time is past the ask by the wait |
| close | any device, or the recovery key | at once, and counts as a "no" |

- **Accept** is the contact's app answering by itself. The device that named someone knows the first key; after
  this only the contact's devices know the one that counts. So a device removed later can't ask in the
  contact's name.
- The week is counted by the log's time, so by the Worker alone. A Worker that lies can shorten it; the
  boxes' own count, 14 days from the ask at the least, stands all the same.
- A device that is asked to be removed can't name or open. If its removal is asked within the
  week (the recovery key's own takes a week to be done), or the recovery key is replaced within it, the naming ends.
- A new recovery key ends an ask and closes what is open.
- One contact at a time. To choose another, the first is ended.
- Asking, taking and every read also carry the signature of a device in the contact's account and the salt: the
  Worker and the boxes each check that the account is still a member and is the one in the hash. A contact
  who left or was removed gets nothing, and the log still doesn't name them.
- Older readers refuse a log with a step they don't know. So it goes as the recovery key's ask went
  (`ROOT_ASK`): one release that reads the steps, with `CONTACTS = "closed"` at the Worker, which then takes
  none; the switch only once no older release is in use.

## How the wait is counted

- **The Worker** by the log's time, which never goes back. It takes the contact's `take` only past the
  wait, and gives `w` only while the log says open.
- **Each box** by itself, as it counts a closed account's 90 days (`core/storage/net` closed.rs): it writes
  the ask down, then asks three independent signed clocks (Roughtime); the latest the first answer allows is
  the start, and the earliest a second, fresh answer allows must be past it by the wait. No answer, or
  answers that disagree, give nothing. Its own clock and the Worker's are never asked. A box that was off
  when the ask came starts when it sees it: later, never earlier.
- An opening by the person needs no count; it is a step signed by their device that the box checks itself.
- **Hiding an ask.** The boxes give nothing unless the log they checked has the ask, and start when they first
  see it there. A person's device reads the log from the Worker and from the boxes' copy; a log that
  differs between them is the fork the devices already catch. So an ask stays
  hidden only if the Worker and every box that device reads from hide it together.
- **A "no" goes two ways**: into the log, and straight from the device to each box, which checks the same
  signature. So the Worker can't help a contact by sitting on it. The same with close and end.
- A box reads the log every five minutes. What goes straight to it counts at the next read.

## What an app answers

One function in core decides, and nothing else writes a page. It puts a thing in only if all of these hold: the
account's switch is on, the app's switch is on, the app **has** the answer, and the app said *in* of this
very thing. No answer, an error, or an app that doesn't know: out.

- An app answers for one thing at a time by its own name for it, so Photos can answer for a photo, Files
  for a folder's file, and Passwords later for a single login. What is in Passwords is a record, not a file,
  so an entry may carry a small sealed record as well as files.
- Every app starts out. One that can't answer can't be switched on, and the page says *not yet*. One new to the
  account shows as not chosen. Passwords' switch stands beside the others, out, until it can answer.
- What other people shared with the person is never offered.

## On the device

`app/recovery` is the person's side and the contact's; `core/accounts/contacts` decides and keeps the spaces.

- **Naming** goes through Friends: the contact is one of the person's friends, and the invitation (the one-off
  key and the salt) is one sealed message in their friends' inbox (people.md), sent again each day until it is
  answered. The contact's app answers by itself, once its new keys are in its own storage. A friend's app from
  before this drops the message unseen, so the page says *not answered yet*.
- **The choices** (the switches, whom the naming went to) are one small record of the person's that merges between
  their devices: the later word counts, and of two at the same second the one that says off.
- **Keeping a space** runs after a sync, and only if this device took in what the others wrote within five minutes:
  one that is behind could let in again what another device just hid.
- **A "no", close or end** is signed, kept on this device, and sent to every box and the log at once. It holds as soon
  as enough boxes have it. If its number in the log went to another step first, it is signed again.
- **What a contact sees of a thing** is the same for every app (`facts.rs`): its name, when it was made, its kind,
  its files, or for a record what there is to read. So the contact's app needs no code of the app it came from.
- **Nothing shows** while the users service says `contacts: false` (`/v1/info`) and nobody was named before.

## Photos

`app/photos/src/photos_contact.rs`. A thing is one original, by what is in it: two entries of the same bytes are one.

- Out: what is in Hidden or Trash, what is kept back or in an album that is, or whose record doesn't read; and so is
  its double elsewhere in the library. If an album kept back can't be read, nothing is settled that time.
- **A contact gets what the person would show.** A photo with edits goes in as a picture drawn with them, a file of
  its own (`photos/contact/<id>-<edit>`), full size, a JPEG with its date and nothing else of the original. The
  original, the small pictures of it as taken and the recipe stay out, for every entry of the same bytes.
  - One switch under Photos', *Originals of edited photos*, off: on, the originals go in beside the pictures.
  - The person's device draws them, half a minute at a time, and until then the photo is out. Each costs about what the
    photo does. One whose edits don't read, can't be drawn, or were made apart on two devices is out. So are a video's.
  - Another edit is another file under another name: the older picture leaves with the space's key, as what is hidden
    does. When Photos is switched off or the contact ends, the pictures are deleted.
  - An edit by a tool this version doesn't know must count as one that doesn't read, once edits keep such tools.
- In with it: a screen-size picture (of one without edits), its name, date, place in time and caption.
  Never its albums or where it was taken beside what the file itself says.
- What is kept back is one small record (`photos/kept-back`, `store/src/kept_back.rs`): the later word counts, and of
  two at the same second the one that keeps back.
- **What leaves an album kept back stays kept back**, by itself: marked before it is taken out or the album deleted,
  and said in one line. What an older app took out was marked when the space was last kept. The person lets it in from
  the photo, or with an album kept back that it is in when that album is let in.

## Files

`app/files/src/contact.rs`. A thing is one of the person's own files, by the name they see; never what an app keeps
in the same storage (files.md, Names), nor a shared space's.

- Out: a file kept back, or one in a folder that is, however deep, also if it comes there later.
- What is kept back is marked like a star, by a small file of its own (`.commonty/files/kept-back/`). The mark goes
  on the new name before the file is renamed or moved, and a copy gets it too.
- **What leaves a folder kept back stays kept back**, by a mark of its own put on its new name first, and said in one
  line: moved, renamed, copied, or put back from Trash under another name. So does another device's version of a
  file kept back, which has a name of its own. Only the person's word lets it in.

## Threats, and the test each gets

| Threat | What stops it |
|---|---|
| A stolen device names the thief | the unlock again, the week, every device and both addresses told, any device ends it |
| A stolen device of the contact's asks | the wait, and the person is told |
| The Worker's clock is wrong, or it lies | the boxes' own count |
| A box's clock is wrong | never asked; signed clocks, both ends taken at their latest and earliest |
| The Worker, or some boxes, hide an ask or hold back a "no" | the other's log; the "no" sent to both |
| The Worker and the contact together | the boxes' part |
| A majority of boxes and the contact together | the Worker's part |
| The Worker and the boxes together | the contact's part |
| Something is hidden after the contact got a part | every part is new and the old list is gone |
| Something is hidden while the contact looks | the boxes refuse its bundles at the next read, but for those something else that is in shares; his app reads the list anew before each copy |
| A device is removed | every part is new, and it never had the contact's own key |
| A contact leaves or is removed | membership is checked at each ask, part and read |
| An old step, list or share is sent again | running numbers; a box never takes a lower one |
| An app that doesn't know, or fails to say | out |
| What was cropped away or covered is in what a contact gets | an edited photo goes in as drawn; its original only by a switch that is off |
| Something is taken out of a kept-back album or folder, or the album is deleted | it is marked first, and stays kept back |
| An app's entry names another person's file, or a pack | refused by the one function |

## Sentences that stop being true once it is on

Not changed now. Each is true while the switch is off:

- `docs/policies/privacy.md`, the short version: "with keys only your devices hold. Nobody else can read them".
- `workers/site/pages/index.html`: "Nobody else can read a byte of it. Not even us."
- `workers/site/pages/privacy.html`: "Nobody but you can read"; "with keys only your devices hold"; and in
  "Yours to recover": "nobody can do it behind your back" (still true in its sense, but it should say that
  a person can choose someone).
- accounts.md: that there is no way in for anybody else when devices and recovery key are lost; storage.md:
  "Only the owner can read their data" and "Only the owner's devices hold the keys to their files."

## Programs and the command

`commonty recovery list`, `things` and `save` (cli.md), behind a switch of their own, off: how a contact stands, what
somebody let this account open, and copies of it among one's own files. Naming, ending, "No", opening and the switches
are account actions, so no request from outside the app says them (agent.md): a program that could name a contact, or
turn an app on, could hand the files to somebody else.
`photos album-keep-back` and `files keep-back` keep something back, which only ever closes; letting it in again is done in the window.

## In which order

1. This page. 2. The model (`proofs/model/Accounts/Contacts.lean`): never early, never what was kept back.
3. Core: the steps, the parts, the space and the one function, the boxes' and the Worker's halves.
4. The page in Settings, the contact's side, the printed page, and the same through the CLI.
5. Photos, then Files.

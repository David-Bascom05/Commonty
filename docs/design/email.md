# Email

Status: receiving, the hold, aliases, mail between members, notices and the
app's inbox are built and tested, not deployed. Sending to outside addresses
later. What is and is not yet is listed at the end.

## Addresses

- Every member gets `username@commonty.org` when they join. A renamed account
  keeps receiving at its old names, which stay reserved to it for good.
- Aliases: up to 100 per member, at most 10 new a day, each can be switched
  off. An alias always holds a dot (`shop.x7f2@commonty.org`), which a username
  never can, so the two never meet; an alias is never reused, even once
  switched off.
- Mail to an address no one holds, or to a switched-off alias, is refused with
  an ordinary bounce. So is `name+tag@`: there is no plus addressing, aliases
  do that job. Reserved names (`postmaster`, `abuse`) are held by nobody and
  bounce too.

## Receiving

- Cloudflare Email Routing hands every message to the mail Worker, with
  Cloudflare's sender checks (SPF, DKIM, DMARC) done.
- The Worker streams the message into a Durable Object, which seals it in 1 MiB
  pieces as it arrives (AES-GCM, pieces bound in order as in age's STREAM),
  under a key sealed to the member's public key, with a small sealed summary
  (sender, subject, date) for the inbox list. Nothing unsealed is stored.
  Cloudflare sees each message once as it passes, as any receiving server
  would.
- Messages up to 25 MB, Email Routing's limit. Measured on the free plan
  (2026-12-03): a Durable Object sealed 24 MB in each of 8 runs; it has the
  time for it, the Worker alone does not.
- The key mail is sealed to is the mail key of the account's current key
  generation (storage.md, Keys), published in the names table the users
  Worker signs; newer generations open older mail. After a revoke, mail is
  sealed to the old key until the table carries the new one, so the revoking
  device publishes it at once.
- The hold signs the summary with its own key, in the fleet's public files;
  the app believes the sender checks and the From address only under that
  signature. The checks themselves come only from the Cloudflare ARC set whose
  seal and message signature verify for this very message, From and envelope
  sender; anything else is shown as unverified, never as passed.
- The member's boxes take the sealed message from the hold and keep it in the
  member's incoming queue, where it counts against their limit. A raw box
  count cannot prove home diversity or complete recovery metadata, so box
  acknowledgements no longer release the hold. The unlocked app saves the
  message and index through ordinary storage and obtains an immutable recovery
  commitment before acknowledging the hold or deleting queue aliases. The
  stored message, index and mail-generation keys then use the same recovery
  guarantee as every other personal file. Unadmitted incoming mail remains
  explicitly pending; it is not a protected save. One-home bootstrap remains
  best effort with a persistent warning. Queue data is captured on write and
  protected by the authority's minimum retention even after logical deletion.
  Until accounts' upload tokens, a box counts mail against a mail budget its
  secrets give per member, and never fills past the fill limit; over either,
  mail waits in the hold.
- Mail is kept in Commonty only. Forwarding to an outside inbox may come later.

## Which boxes collect

Nothing is set by hand. A box with the mail service takes mail for the members
of the users log (not removed) whose space it holds. The hold answers it only
once the member's device has named it: after each sync that changes them, at
once on a removal, and once a day besides, the device says every box of the
account with when it was added or removed. The hold keeps the newest word per
box, so two devices with different views come to one list and neither brings a
removed box back. A list set before stays; only a removal takes a key out. At
most 16 boxes may collect: those already named stay, further ones are left out
(the device notes it in its log).

A removed box is refused at its next request and its socket is closed as soon
as a device says so: at once if the removing device is online, else at its
next sync.

Threats, each with a test (`workers/mail/worker.test.mjs`,
`app/mail/src/e2e_mail.rs`): a stale device brings a removed box back; the
first list from a device cuts off a box that collects now; a removed box keeps
collecting; a new member's mail waits for an admin.

## Reading

Opening Mail draws the list this device already has and waits for neither the
network nor the recovery step: new mail is taken in behind it (`takeIn`) and
appears. Replies to outside addresses are not built yet; the message says so.

- One inbox, in the app (app.md), with filters. Mail from members is marked as
  end to end.
- The Worker only labels the sender checks. All filtering happens in the app,
  on decrypted mail: a learning spam filter that each member trains by marking
  mail, whose state syncs between their devices sealed like any other file.
  Search runs on the device.
- On mail from outside, Reply is greyed out, with the tooltip "Commonty does
  not currently support replying to this address".
- Messages are read in the app: their parts, encoded headers and charsets.
  A display name that looks like another address shows the real one first.
- HTML mail is cleaned in the app (no scripts, styles, forms or frames) and
  shown in a sandboxed frame. The email's own scripts are never run: the
  frame runs only the app's fixed click script, allowed by its hash, which
  tells the app which link was clicked and which key was pressed (Mail's keys
  work on after a click into the message), and nothing else. Nothing remote is
  ever loaded, so no tracking pixels: images are shown only when they are
  part of the message. Links show their real target and open in the system
  browser only from the app, after a click.
- A conversation is mail to and from one member under one subject. It is
  worked out from the list at each look and kept nowhere; a subject without
  its "Re:" begins another, and a search shows each message it finds. Its row
  is its newest message with their number; the others stand around the open
  one, unread ones open. Archive, Spam and Mark read take all of it.
- The list shows a message's first words, a hundred characters without what it
  quotes. They are in a file of their own beside the list (`mail/words.json`),
  sealed and synced as it is: a version that does not know it, which writes the
  list without what it does not know, leaves it alone. They are taken as mail
  comes in and as a message is sent; of older mail behind the window, newest
  first, from the messages still on this device, and of any other when it is
  read anyway (opened, in a conversation, by a search). No message is fetched
  for them, and the list never waits for them: its row has no such line until
  then. A deleted message's words go with it. The file lost, it is made again.
- Several selected messages are labelled at once, and a label is a whole
  conversation's.
- A search looks through the inbox, the archive and the sent mail at once, and
  through spam from there.
- The list works from the keyboard; `?` shows the keys. Several messages are
  archived, marked spam or marked read as one change of the list.
- Archive puts a message out of the inbox and its count, and nowhere else: it
  is under Archive, its labels, its address and a search. It is kept as the
  label `" archived"`, with a space before it that no one can type, so it syncs
  and merges as labels do and a person's own label `archived` stays a label; a
  version that does not know it shows the message in the inbox.
  Archive and Spam have Undo.
- Attachments are listed with name, type and size, and saved where the
  person picks; no other program is ever started with one. A file that has a
  viewer ([previews.md](previews.md)) can be looked at in its message: only
  when the person asks, read in the viewer's worker as every file there, and
  held by the app no longer than its last piece or the lock.
- Files are attached from the system's dialog or dropped on the window while a
  mail is written; the app keeps their paths, the window never names one.
- Member mail can carry files, sealed whole with the message (25 MB in
  all). The sender keeps a copy, sealed to their own mail key, as sent, on
  all their devices.

## A large mailbox

What is asked for by the screen costs the same however much mail there is,
where the list's one file allows:

- The list is decrypted and parsed once per change of it, kept in the
  sitting's memory (a lock drops it) and read from there.
- The screen asks for 100 messages at a time, and more as it is scrolled.
- A search reads the texts this device keeps for it: in small letters, the
  first 64 KB of each message, compressed and sealed to a key of this
  device's, in a file of the app's (`mail-search-<account>`), which is never
  synced: the index every app's search uses (search.md). They are taken when a message is read anyway, and behind the window
  from those still on this device; none is fetched for it. A deleted
  message's text goes with it, and the file lost or damaged is made again.
  Messages it does not have are read themselves, at most 300 a page, newest
  first.
- New mail is shown and opens before it is saved, from the sitting's memory.
  Its copies on the boxes stay until it is saved, so an app that closes
  meanwhile takes it in again. Of a great many at once the first twenty are.
- Opening a message reads that message. The screen marks it read behind it,
  so opening never waits for a sync.
- A look for new mail that finds none, with the list unchanged, reads nothing
  of it. The boxes and the mail service are asked with the client lent, so
  reads and locking go on meanwhile.

## Mail kept on this device

- "All mail", under the folders (on a phone in the list's menu),
  keeps every message with its attachments here, to be read with no
  connection: inbox, archive and sent, no spam. It is the shared piece
  (storage.md, Kept on this device), its one id `all`; Mail says which files
  the messages are (`app/mail/src/mail_here.rs`).
- New mail follows by itself. A message marked as spam or deleted is let go of
  here, and one marked as not spam comes back.
- Off until a person turns it on, with its size said first.

| Threat | Met by | Tested |
| --- | --- | --- |
| Spam and its attachments are brought to the disk unasked | spam is no part of `all` | `all_mail_is_read_with_the_box_away_and_spam_is_not_kept` |
| A list that cannot be read yet lacks messages, and they are thrown out | an error, on which nothing goes | `a_list_not_read_yet_lets_go_of_no_mail` |

## What grows

Still growing with the mailbox: a change to one message (read, spam, a label,
new mail) rewrites the whole list, behind what the screen shows, and a search
that goes to the end looks through every text once.

## Drafts

A mail being written is saved by itself: after a pause, at least every second
while the person types, and at once when the screen is left, the app hides,
closes or locks. It is on this device's disk first (sealed to the device's key,
written beside, synced, renamed, the folder synced), which works locked,
offline and during a sync, and goes into the account's storage after. A draft
is one name, `mail/drafts/<id>`: who it is to, the subject, the text and the
list of attached files, each kept under a random name (text is
at most 1 MB a save; the files with it 25 MB as sent). Mail opens on the draft
that was open when the app locked, quit or showed another screen, at the same
place. A reply is written under the message it answers, and
**Quote** puts that message's text into it; what a message quotes at its end is
folded away; opening another message
leaves it under Drafts. Sending or discarding removes it on every device; a discarded one is
removed 10 seconds later or at the lock, so that its Undo brings back all of
it.

Two devices that typed on one draft keep both texts: the newest is the draft,
the other is shown beside it until the person deletes it or opens it as a
draft of its own. Sending or discarding takes away only what was seen: text
typed elsewhere since stays.

Saving is core's one way to save (`device.saves("mail")`, layers.md), which
takes no files: an attached file goes into storage when it is picked
(`mail/drafts-files/<random>`; its hash is in the sealed draft alone, so the disk
does not tell which file it is), and goes when no draft names it. While a draft
cannot be read (its text on a box, or written by a newer version), it may name
any file, so none goes. While a save
fails, the screen says so and tries again until it is saved.

A send is written down on this device before the message goes and again once
the mail service has it: cut off after that, the draft is let go at the next
look. Cut off before an answer was heard, the draft stays and says it may
already have been sent. An attached file a removal took that another device's
draft still names is read back from what storage keeps of deleted files (90
days) and put back.

Threats, each with a test (`app/mail/src/drafts/tests.rs`,
`app/mail/src/e2e_mail.rs`):

- the app locks while the person types: the last words are saved, and there
  after the unlock;
- the app is killed at any moment: the last save that returned is there, whole;
- there is no network: saved here, sent when there is one;
- two devices, or two windows, type on one draft: neither text is lost;
- a device that missed the send brings the draft back: it does not;
- the window names something outside the drafts: refused;
- someone reads this device's disk: what is kept is sealed.

A draft may be the only copy of what a person wrote, so what is kept of it
(the save, the note of a send, which draft was open) is never taken for "not
there" because it could not be read. No file is nothing. One that cannot be
read now is said, nothing is written over it, and no attached file is removed
while it might name one. One that does not open is set aside beside itself,
never deleted, and said.

## Sending

A draft's message has one id, made from the draft's own random id (which
only the sender's devices know) and everything the message says. Sent again
unchanged, from this device or another, it is the same message: the hold
answers that it has it, or takes it and the recipient, who has that id, drops
it. Changed words make another message. The keys are new each time.

| The app stops | What is left | Sending again |
|---|---|---|
| before the service has it | the draft, said to be perhaps sent | sends it |
| after, the answer unheard | the same | one message arrives |
| after the Sent copy is kept | the draft | adds nothing, and lists the copy if it was not listed yet |
| after the answer, before the draft is let go | marked sent | the next look lets it go |

The Sent copy is kept before the draft is let go. A send with no draft (a
program on this computer) has a random id: asked again, it sends again.

## The list and the filter on several devices

The inbox list (`mail/index.json`) and the spam filter (`mail/filter.json`)
are one synced file each, and every device writes them. Two that write before
syncing leave a current version and a conflict copy.

Threats, each with a test (`core/storage/store/tests/merged.rs`,
`core/mail/seal/tests/merge.rs`, `app/mail/src/lists/tests.rs`):

- Another device's change is lost because only the current version is read:
  every live version is merged.
- A mark taken off comes back, or a new mark is taken for a stale one: the
  merge is three-way, from what each copy was made from (the storage
  history), so only a change counts.
- A crash mid-merge loses a copy: the merged file and the removal of the
  copies are one commit.
- A file that cannot be read is taken as empty and written over: it is an
  error, and the file is kept.
- A release before this one writes beside: the files' format is unchanged,
  and what it writes is merged like any copy.
- A deleted message returns: an entry whose message file was deleted is not
  shown, and the repair only lists stored messages.
- Entries an earlier release already lost: a repair lists stored messages no
  list holds, as older versions of the list had them, else from the message
  (shown unverified, as nothing vouches for its sender any more), all as
  read, without notifying.

Where history has let a common version go, the copies are joined without
one: every message and label of both, read if read on either, "not spam"
over "spam". Releases before this one cannot delete a list entry, so a
message missing from one copy is never a deletion.

When the newest list is not readable on a device yet (it is still only on the
other one), it shows the last list it had, with one quiet line saying so, and
holds new mail until the list can be written; box copies stay until then. That
copy is sealed to the device's key. A person is never shown a file name or a
hash. A device that has never read the list shows it empty, with the same line.


## "You have mail" on phones

- A phone is locked whenever the phone is (app.md), so it cannot ask the
  boxes for mail. Instead the mail service wakes it: when a message is whole
  in a member's hold, each of their phones that left a push address gets a
  Web Push message (RFC 8030) with the same four bytes every time, encrypted
  to the phone's own push key (RFC 8291) and signed with the service's VAPID
  key (RFC 8292). No sender, subject, size or key; the phone says "New mail"
  and nothing else, and unlocks nothing. The mail is taken in at the next
  unlock.
- A phone leaves its push address signed with its device key, one per
  device; the service forgets it when the names table no longer lists the
  device (revoked) or when the push service says the address is gone.
- The transport is UnifiedPush: the phone's distributor app (ntfy, which can
  be self-hosted, or any other) gives the address, and the service pushes to
  it. Chosen over Firebase Cloud Messaging because UnifiedPush needs no
  Google account, project or server key, works with any distributor
  including one on our own boxes later, and the payload is encrypted end to
  end whichever carries it. FCM would wake a stock Android phone with no
  distributor installed, but needs a Firebase project and Google's service
  account key in the Worker, and Google sees every wake; it can be added
  later as one more distributor (UnifiedPush's FCM distributor) without
  changing the service. Without a distributor the phone still says new mail
  after its next sync while unlocked.
- What the push service and the distributor learn: that a phone was woken,
  when. Nothing else.

## Between members

- No mail servers. The sender's app seals the message to the recipient's key
  and stores it in their inbox through the boxes. Nothing between them can read
  it. The sealed message goes by way of the recipient's hold (a sender's
  device cannot write in another member's space on the boxes), which keeps it
  as it came; their boxes take it as any other.
- The sender's device signs the message, its summary, the address and the
  recipient's key: the recipient's app shows it as from that member's
  username only when a device the names table lists for them signed it for
  this very recipient, else as unverified.

## Notices to members' own inboxes

- At sign-up a member's outside email is added to Cloudflare as a verified
  address; Cloudflare sends its own confirmation, and once clicked the address
  is the member's confirmed email. Invites start the same way: Cloudflare's
  confirmation, then Commonty's invite.
- After that, Commonty emails that address about three things only, through
  Cloudflare, free, from commonty.org: invites, signing in (a new device
  added to the account), and "Is this you?" (a removal of one of the
  account's ways asked, and when it takes effect; accounts.md, Losing
  things). And when the address itself is changed, the old one is told ("Is
  this you?"), and for a week every address changed away from still hears
  of removals asked and of later changes, so a changed address hides
  nothing; a way whose removal is asked cannot change it. Nothing else for now.
- "Is this you?" from a vouched way's ask carries one link, to the users
  Worker (`/v1/is-this-you`), signed with the users key and naming the ask,
  no secret. Its page asks once more; the button puts that ask on hold until
  the recovery key decides it. The mail Worker builds the link itself from
  the token it is given (`USERS_ORIGIN`), so a notice never carries a link
  of anyone's choosing.
- Cloudflare allows 200 verified addresses per account. Cloudflare holds the
  list of members' outside addresses: the one exception to email staying
  private.

## Sending to outside addresses: later

There is no free way to send to anyone without a company in between, which
the prior-art search confirmed (sending from a home connection is refused:
no reverse DNS, residential blocklists). The options, for when it is decided:

- A free relay (SMTP2GO, Resend, Brevo): good delivery; the relay can read
  outgoing mail; monthly limits; free plans can change.
- Cloudflare verified contacts: an outside person confirms Cloudflare's email
  once, then members can send to them free; 200 addresses in all.
- Cloudflare's paid sending: 5 dollars a month for 3,000 emails.
- Cloudflare's `reply()` answers only the sender, once, within seconds of a
  message arriving: auto-replies at most.

## What is proved

1. Every address delivers to at most one account, through renames and aliases
   made and switched off in any order.
2. Nothing unsealed is ever stored: the hold, the boxes and storage only ever
   hold sealed pieces.
3. Sealed pieces cannot be dropped, reordered or swapped between messages
   unnoticed.

## Later

- Organisation addresses (`family@commonty.org`), once organisations' shared
  keys exist. Their names already share the username space, so they cannot
  collide.
- Forwarding to an outside inbox.
- Sending to outside addresses (above).

## Built and not yet

Deploying and the interfaces: [../internal/mail.md](../internal/mail.md).

Built (`workers/mail`, `core/mail`, `os/services/mail`):

- Addresses and aliases: the rules in `core/mail/core`, the directory in the
  mail Worker, with the limits; the names table the users Worker publishes.
- Receiving: Email Routing to the Worker, streamed into the hold and sealed
  in 1 MiB pieces as it arrives, the signed sealed summary, bounces, the size
  limit, sender checks from Cloudflare's verified ARC set.
- The hold: signed list, fetch and acknowledge by the member's devices and
  the boxes they name; the box's fetcher keeping sealed mail in the member's
  space within its budget. A fetching box keeps a hibernating socket on the
  hold (`Hold.watch`) and is told "mail" as some comes; it also looks every
  two hours in case the socket was down (docs/internal/cloudflare-budget.md).
- "You have mail" on phones: push addresses left signed by devices,
  content-free Web Push wakes with VAPID (`workers/mail/push.js`), forgotten
  for revoked devices and gone addresses; the phone's UnifiedPush side in
  the app (`app/android/.../Push.kt`). Tested in the Worker's tests and from
  end to end on the Android emulator (tests/android).
- Mail between members: sealed and signed by the sender's app
  (`commonty-mail`), delivered through the hold.
- Notices: invites, new devices, address changes and "Is this you?", to addresses
  Cloudflare confirmed, asked for by the users Worker from its outbox, which
  also publishes the names table (`core/accounts/worker`, `mailside.rs`;
  both Workers tested together in `core/accounts/client/tests/mail.rs`).
- The three proofs above, in the model (`proofs/model/Mail`), and the
  directory's steps, the hold's drop rule and the pieces' order on the Rust
  (`proofs/code/mail-lean`).
- Reading in the app (`app/mail/src/mail.rs`): what the boxes keep taken in
  at each listing, opened, kept as the member's own files with the index;
  one inbox with filters (unread, from members, an address, a label, spam);
  member mail marked end to end with the sender's username; outside mail
  labelled verified or unverified, Reply greyed out with its tooltip; mail to
  a member written and sealed on the device; aliases made and switched off;
  the learning spam filter, trained by marks, its state a sealed file synced
  like any other; search on the device, in the messages' decoded text.
  Tested from end to end with the mail Worker (`app/tauri/src/e2e_mail.rs`).
- Messages in the app (`app/core/src/message.rs`): MIME parts read with
  mail-parser (mixed, alternative, related, nested messages; RFC 2047
  headers; charsets), HTML cleaned with ammonia for a frame sandboxed with
  scripts alone allowed, whose policy runs only the app's fixed click
  script (the window's audit holds it), only the message's own images,
  links opened in the system browser by their place in the app's own parse
  of the message, never an address from the frame, attachments saved
  through the system's save dialog, display names dressed as other
  addresses; files attached to member mail; the sender's copy as sent.
  Tested on real-world and hostile fixtures (scripts, event handlers,
  `javascript:` links, CSS loads, remote images, oversized attachments,
  nested multipart and HTML bombs).

Not yet:

- Counting mail against the member's whole storage limit (upload tokens).
- Sending to outside addresses, organisation addresses, forwarding: later.

### Bans at the mail edge

Decided with David 2026-12-06: the mail Worker checks bans from the signed
names table it already holds, not by asking the users Worker for each
message. The users Worker puts each account's ban state (active, export with
its deadline, purged) into the table and publishes it the moment a ban, an
extension or a device change is ordered, and again every five minutes
unchanged; the table carries the time it was signed.

- Sending, receiving and alias changes need an active account; acknowledging
  (which can drop retained mail) too. Listing and reading need an active
  account, or a banned one before its export deadline.
- On a table older than fifteen minutes the mail Worker allows reading only,
  so keeping the users Worker away does not keep a ban or a removed device
  out. Mail from outside is then told to come again later, as is mail to a
  member whose mail key is not published: the sender's server tries again. It
  bounces only where the table states a ban, or at an alias nobody holds.
- External mail to a banned account is refused, so it cannot keep filling
  the account's storage; a banned member's device cannot send to others.
- A purge in the table makes the account's hold drop what it keeps, record
  that it did, and refuse anything after, including a message already
  streaming in. A deadline passing deletes nothing.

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
  work on after a click into the message), and nothing else. The frame
  loads nothing remote, so no tracking pixels: images are shown only when
  they are part of the message, or asked for (Pictures from other servers).
  Links show their real target and open in the system
  browser only from the app, after a click.
- Pictures from other servers are fetched only when the person presses Show
  pictures, for that one message, and never in Spam. Beside the button stands
  "The sender can see that you opened it." Nothing is remembered: the message
  opened again shows none, and neither do others from that sender. Those that
  stand in a message are printed with it, from the app's memory: nothing is
  fetched for a print, and a lock empties it.
  - The app fetches them, not the frame, whose policy stays as it is: it gets
    them as data. No cookies, no referrer, no name of the person or the device.
  - Only https, on its own port and without a login in the address; an http
    address is asked for over https. The app looks the name up itself, and a
    name with even one private address among its answers is refused whole; the
    connection goes to the addresses that passed. Redirects, at most three,
    are followed one by one under the same rules. This is one piece with the
    website icons of Passwords and the link cards of Pages (`core/web`).
  - At most 100 pictures, 5 MB each and 15 MB together, within 20 seconds.
  - PNG, JPEG, GIF and WebP, known by their first bytes, of at most 40
    megapixels. No SVG.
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
- A search looks through the inbox, the archive, the folders and the sent mail
  at once, and each message found says where it is when that is not the inbox.
  Begun in a folder, a label or the like, it is a press away in that alone, and
  ends there again. Spam and the Trash are searched from there. Each word typed has to be said somewhere in a
  message, in any order: by its subject, its sender (of sent mail, its recipient)
  or its text. `"a phrase"` stays together, and `from:`, `to:`, `subject:`,
  `label:`, `has:attachment`, `is:unread`, `is:read` and `is:starred` mean what
  they do in other mail programs; so do `after:2026-03-09` (that day and later) and `before:` (up
  to the day before), also with a month or a year alone.
- The list works from the keyboard; `?` shows the keys. Several messages are
  archived, marked spam or marked read as one change of the list. All takes
  the rows that are listed; where there are more, a line under the bar offers
  all of the folder, or all a search finds. Those further down are read then,
  and drawn as the person gets there. More than 500 are not marked spam at
  once, as each is read for the filter.
- Archive puts a message out of the inbox and its count, and nowhere else: it
  is under Archive, its labels, its address and a search. It is kept as the
  label `" archived"`, with a space before it that no one can type, so it syncs
  and merges as labels do and a person's own label `archived` stays a label; a
  version that does not know it shows the message in the inbox.
  Archive and Spam have Undo.
- A star is on a message and shows on its whole conversation; taking it off
  takes it off all of it. It is the label `" starred"`, kept as `" archived"` is,
  and moves nothing: under Starred is what has one, sent mail too, but not Spam
  and the Trash. A star in old mail brought in is one here. A version that does
  not know it lists `starred` among the labels.
- Snooze puts received mail out of the inbox and its count until a time; under
  Snoozed it is listed with that, the soonest first. A label, its address and a
  search have it as before. The time is kept in `mail/later.json`, sealed and
  synced, by message; of two devices' choices for one message the later stands.
  The clock of whatever device looks ends it, and nothing is written then: the
  message stands in the inbox where it came back. Archived or thrown away
  meanwhile, it is there. The message itself does not change, so an older app,
  which leaves the file alone, shows it in the inbox.
- Send later: the draft stays a draft, and the same file has, by draft, the time
  and a hash of what it says. The first of the person's devices that is open
  and unlocked at that time sends it, as one that waited; no text and no time
  goes to a server for it. It does not go if it says anything else by then, was
  discarded, or has two versions. A device that has not synced since shortly
  before the time waits for that first, 3 minutes at most, so that it knows what
  the others did. Two that send it all the same send the same ids, and it
  arrives once. A version that does not know of the time does not open the
  draft (Drafts, below).
  Of Send with no line, a time given and a time taken back, the later choice
  stands, on whichever device it was made: a draft that waits and is given a
  time does not go before it, and Send ends the time.
- Delete puts a message into the Trash, with Undo; Put back brings it to where
  it was. Nothing is deleted for good: the Trash is not emptied, by hand or by
  age. It is the label `" trash"`, kept as `" archived"` is, and all else known
  of the message stands beside it (its archive, its spam mark, its labels), so
  it goes back by taking the label off. What is in the Trash is in no other
  folder, count, conversation or search. A version that does not know it shows
  the message where it was, with `trash` as a label on it.
- **Printing** (`app/tauri/src/print.rs`). The message's frame keeps its limits
  and cannot print. The app makes a page of its own (`message::print_page`): who
  it is from and to, the date, the names of attached files, then the message as
  it was cleaned. It opens in a window that runs no script, is named by no
  capability, so no command answers it, gets its page once, and goes nowhere
  else. The app prints it through the web view's own print call, and it goes at a
  lock, the system's dialog with it. On Linux that window is never shown. On
  Windows the dialog is drawn inside the window and on macOS it hangs from it, so
  there it shows and the person closes it. Android's web view has no such call:
  Print is not offered on a phone.
- Attachments are listed with name, type and size, and saved where the
  person picks; no other program is ever started with one. A file that has a
  viewer ([previews.md](previews.md)) can be looked at in its message: only
  when the person asks, read in the viewer's worker as every file there, and
  held by the app no longer than its last piece or the lock.
- **Save all** writes a message's files into the folder the person picks, each
  under the next free name, so nothing there is written over. A phone's dialog
  takes one file: there they are one zip, named as the subject.
- Files are attached from the system's dialog or dropped on the window while a
  mail is written; the app keeps their paths, the window never names one.
- A mail whose own words say that a file is attached, and that has none, is
  asked about once before it goes (`screens/mail/forgotten.js`): English words
  only, on the device, and rather silent than wrong. What is quoted, forwarded
  or in the signature is not asked about.
- Member mail can carry files, sealed whole with the message (25 MB in
  all). The sender keeps a copy, sealed to their own mail key, as sent, on
  all their devices.

**Folders.** A person makes folders of their own, up to three deep. A message is
in one place: the inbox, the archive or one folder. In a folder it is archived
and has the folder's whole name ("Work/Clients") as a label, so an older app
shows it in the archive under that label. Which labels are folders is in
`mail/folders.json`, sealed and synced beside the list, with what became of
those renamed or deleted: mail another device filed there meanwhile follows the
new name, or goes back to the inbox. Deleting a folder deletes no mail. Sent
mail stays in Sent; a message in Spam or the Trash is in its folder again when
it comes back.

**Labels.** Each label has a colour out of seven, or none, and a place: the
person drags them, and new ones come last by name. Both are in
`mail/labels.json`, sealed and synced beside the list; a message has a label's
name alone, so an older app shows the labels grey and by name and leaves the
file alone. Two devices that change it apart are joined label by label, a
colour apart from a place; of two colours for one label the later stands. A
label in no message keeps both for when it is used again.

**Signature.** One plain text, at most 2,000 characters, in
`mail/signature.json`, sealed and synced. The window puts it under a new mail,
a reply and a forwarded one as ordinary text, which can be changed and cut; a
mail with nothing but that is not kept as a draft. Of two written on two
devices at once the later stands, and the other is a copy in Mail's settings
until the person uses or deletes it. An older app leaves the file alone.

**Groups.** People a mail goes to together, under one name, in
`mail/groups.json`, sealed and synced: at most 200 groups of 50 people. To, Cc
and Bcc offer a group by any word of its name and take its people, whom the
person then sees; no mail and no draft names the group. Two devices' changes are
joined by group and by person: whom one added is in it, whom one took out is
not, and a group deleted on one and changed on the other stays. An older app
leaves the file alone.

**Holiday notice.** While a person is away, whoever writes to them is told, their
devices being off too.

- Who answers: the mail service, in the person's hold. A box cannot: it holds
  sealed mail and does not see who wrote it, and mail from outside is only
  open while the service seals it.
- What it must be able to read: the notice itself, its days, and whether it is
  for people outside too. It reads no mail for it. Whoever writes gets the
  same words, so they are no secret from it; the settings are the only place
  where they are written.
- What it keeps: that notice, and a keyed hash and a time for each sender
  answered (at most 1,000), gone after four days or with the notice.
- A member is told beside the answer to their app's delivery, with a signature
  over the notice by one of the person's devices. Their app checks it against
  the users log and puts it into their inbox as mail from that member. The
  service can hold a notice back, and cannot make one.
- Somebody outside is told with Cloudflare's reply to their mail, and only once
  mail to people outside is switched on. It costs nothing of the relay's plan.
- Once per sender in four days, and once more for a new notice. That a sender was
  answered is written down first: an answer that fails is not tried again.
- Not answered: what a list or a machine sends (`Auto-Submitted`, `List-*`,
  `Precedence`, `Feedback-ID`, no-reply and bounce addresses, an empty
  envelope sender), mail whose From fails DMARC or differs from its envelope
  sender, and mail that names the person in neither To nor Cc.
- Mail to one of the person's other addresses is not answered: the words may
  say whose it is.
- Nor is somebody outside whose mail the person has in Spam, or whom they
  blocked: an answer tells a spammer that the address is read. The spam filter
  is on the devices alone, so the service cannot ask it: whoever writes for the
  first time is answered even if a device then puts the mail in Spam. The
  devices leave those senders (at most 1,000) beside the notice, as hashes over
  the account and the address. That is no list to read, but of somebody who
  writes the service can tell that they are on it.
- The device that left the notice must still be the person's when it is
  answered with, by the names table of that moment. One removed says nothing any
  more, and any device that is there may put its own in that place, which each
  does after its next sync.
- `mail/holiday.json`, sealed and synced, has it for all their devices; of two
  written at once the later stands. Each device tells the service the newest it
  knows, and the service keeps the newest it was told. It ends by the
  service's clock, with no device there. An older app leaves the file alone; an
  older mail service knows no notices, and the app then offers none.

**Filters.** What a person has done with mail as it comes in: for mail from
somebody, to one of their addresses, with words in it or with a file, into a
folder, the archive or the Trash, a label, marked read, never in Spam. A filter
takes what is all of what it asks for. They are in `mail/rules.json`, sealed
and synced beside the list, joined by filter when two devices changed them.
Each is done where a message is taken in, before it is in the list, so once,
whichever device takes it in; what the person does with the message afterwards
stands. Where two name a folder, one of them does, the same on every device.
"Never in Spam" is for mail whose sender is proved: a forged one stays there.
Mail that is here already is left alone unless the person asks; then a message
whose text is not on the device is counted and not fetched. That run has Undo
until the next one or the lock: what it changed goes back, but for what was
changed again since, and the filter stays. An older app leaves
the file alone and does nothing by it.

**Old mail.** Brought in from another mailbox by IMAP, or on a computer from an
mbox file or the zip Google Takeout makes with one in it, all in Mail's
settings. It is read on the device, piece by piece behind the window, and sent
nowhere but, sealed, to the person's own boxes.

- Takeout writes Gmail's labels in each message (`X-Gmail-Labels`): Inbox, Sent
  and Unread stay what they were, the person's labels become their folders, and
  Spam, Trash, drafts and chats are left out, and said to be. Of a message with
  several labels, the first by name is its folder; the others are shown on it.
  In a file without such labels (Thunderbird) the file's name is the folder.
- A message's id is made from its bytes, so the same file chosen again, or one
  that holds some of the same mail, adds only what is missing. What the person
  did with a message stands.
- How far the files are read is kept on this device alone, sealed to its key
  (`mail-old-<account>.sealed`: their places, sizes and dates, where the next
  message begins, the counts), each time what came before is in the list. After
  a lock or the app's end it goes on from there by itself; a file that has moved
  or changed is said, and picked again. A Stop, the end and a removed device let
  it go. Another mailbox does not go on: its password is not kept.
- An mbox file may go on in the next zip: a part that does not begin with a
  message is read on from the part before it, in the order of the files' numbers.
  A part missing before or after is said, and a message cut off is not taken.
- The files are never in memory. What grows with the number of messages is the
  mailbox itself, open: the list, and what storage knows of each file.
- Nobody vouches for it: it is unverified whatever its headers say, and never a
  member's. Filters and the spam filter are not asked, and no phone is told.
- Another mailbox is asked by this device itself (`app/mail/src/server.rs`),
  over TLS on port 993 and with a certificate the public roots vouch for, or
  not at all. The person gives its address and an app password, and the server
  where the address does not say it. The password is in memory while it runs and
  kept nowhere, so one that was stopped asks for it again.
- There everything is only read (EXAMINE, BODY.PEEK): what is unread stays so.
  Its folders are known by what the server says they are, else by name. Gmail
  has each message once, in "All Mail", with its labels.
- What a message is (when it came, from whom, its subject and date) is asked
  before its bytes: one that is here already, or lies in Spam or the Trash, is
  not read. Of several alike in one second, all are read unless as many are
  here. A lost connection is made again four times, the last after a minute.
- With less than 1 GB free it waits until the boxes have some of it.

## A large mailbox

What is asked for by the screen costs the same however much mail there is,
where the list's one file allows:

- The list is decrypted and parsed once per change of it, kept in the
  sitting's memory (a lock drops it) and read from there.
- The screen asks for 100 messages at a time, and more as it is scrolled.
- A search reads the texts this device keeps for it: in small letters, the
  names of its files and the first 64 KB of each message, compressed and sealed to a key of this
  device's, in a file of the app's (`mail-search-<account>`), which is never
  synced: the index every app's search uses (search.md). They are taken when a message is read anyway, and behind the window
  from those still on this device; none is fetched for it. A deleted
  message's text goes with it, and the file lost or damaged is made again.
  The key is random, made on the device and sealed to its device key. A
  device that learns it was removed from the account deletes both; one signed
  in again, under another device key, begins anew.
  Messages it does not have are read themselves, at most 300 a page, newest
  first.
- A message the person opened stays readable with no box in reach: its bytes,
  attachments with them, are kept on this device, each in a file of its own in
  the app's `mail-opened-<account>`, under a name that says nothing, sealed to a
  key made and removed as the search's is. It is a cache alone: what is in it is
  in storage too, nothing is fetched for it or synced from it, and it holds no
  draft and nothing that waits to be sent. At most 500 MB and a tenth of the
  disk's free space, none over 50 MB; the one opened longest ago goes first.
  Spam is not kept, and a message marked as spam or deleted goes from it. It is
  written behind the window; one that cannot be written or read is as one never
  kept. Mail's settings say how much it takes and clear it.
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

The first versions with drafts know a To, a subject, a text and files, and
save a draft again with those alone. So one that holds more (Cc, Bcc, what it
answers, a forward whose files are not in it yet, who already has it, a file
kept under a name of its own), or that
waits or goes by itself at a time, is saved in a form they refuse: `to` is
null there, and the draft stands beside it under `draft` (`form` 1). They say
that a draft cannot be read by that version and leave it, and its files, as
they are. A draft without any of this is saved as they save it. A later field
that an older version must not lose takes the next `form`.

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
- a device on an older version saves a draft that holds more than it knows:
  it cannot open it, and what it typed before stands beside it;
- the window names something outside the drafts: refused;
- someone reads this device's disk: what is kept is sealed.

A draft may be the only copy of what a person wrote, so what is kept of it
(the save, the note of a send, which draft was open) is never taken for "not
there" because it could not be read. No file is nothing. One that cannot be
read now is said, nothing is written over it, and no attached file is removed
while it might name one. One that does not open is set aside beside itself,
never deleted, and said.

## Sending

To offers names as they are typed: only those the person has written with, from
their own mail, the latest first. Other members are not named there. A name is
taken only when it is pressed or gone to with the arrows.

Send first asks whether the mail could go (`checkSend`: whom it reaches, its
size), and says at once what is wrong. Then the mail waits six seconds, with Undo;
Undo opens it again as it was. It goes at once when the person locks, closes or
leaves the app. Until it has gone it is a draft: an app that ends before that, or
a lock by itself, leaves it under Drafts, and Mail opens on it. A mail that is
refused then is told, with a way to its draft.

Each person's message has one id, made from the draft's own random id (which
only the sender's devices know) and that person, and from nothing it says. It is
the same from every device, and the same whether the mail goes to them alone or
with others. Sent again it is the same message: the hold answers that it has it,
or takes it and the recipient, who has that id, drops it. So once it began to go
its words stand; other words are another mail. The keys are new each time.

| The app stops | What is left | Sending again |
|---|---|---|
| before the service has it | the draft, said to be perhaps sent | sends it |
| after, the answer unheard | the same | one message arrives |
| after the Sent copy is kept | the draft | adds nothing, and lists the copy if it was not listed yet |
| after the answer, before the draft is let go | marked sent | the next look lets it go |

To several people (To, Cc and Bcc, at most 50 together), each person's copy is
sealed to them and handed over on its own, so the mail service needs nothing
new. It sees who sends to whom and when, as for any mail, and so can tell that
the copies belong together, Bcc included. Every name is looked up before
anything goes, and all the wrong ones are told at once. An alias is written as
it was typed, never whose it is.

- Every copy names To and Cc. Someone in Bcc is named in their own copy and in
  the sender's Sent, nowhere else. Reply all goes to the sender, To and Cc.
- That it began, and who has it, is kept in the draft: before the first copy
  and after each. From then on its words stand; "Edit as new email" makes a new
  draft for the rest. A device that has not heard of it can still change the
  words: those who have the mail keep the first ones, the others get the new.
- One that is refused does not stop the rest. With no answer from the service
  the rest wait too. The draft then says who has it, and Send goes to the others.
- Sent has one copy, naming all who have it. When more have, one that names them
  too takes its place.
- An app from before this shows a received one as sent to that person alone, and
  Sent with all the names. It opens such a draft with its words and To, and cannot
  send it; saved there, the draft loses Cc, Bcc and who has it. The ids hold all
  the same: sent again from here, nobody gets it twice.

Forward is a new mail: the words under a short head, the files attached.
The files come while it is written; until they are in, the draft names the message
they are of (`filesOf`). It does not go without them: opened again it asks for them
once more, and where they cannot be had it says so, and they can be left out.

With no answer from the services, or none from the hold, the mail waits: the
draft stays, said to wait, and `mail-waiting/<id>` in the app's folder on this
device holds a hash of just what Send was pressed for (names, subject, text and
files), the aliases the person confirmed (hashed with the account's key), and
whether it is held back. It is written as Send is pressed (`SendSoon`), before
its 6 seconds of Undo and the first try, so an app that ends meanwhile sends it
when it is open again; Undo takes the file away. Where it cannot be written and
nothing answers, the person is told that the mail was not sent. Only that goes: the draft is read again right
before each copy, and one that says anything else, or is gone, stops there. A
discard holds it back at once, before its Undo has passed; Undo lets it wait
again. A draft changed while it goes stays, with its new words. The window tries again after an unlock,
when the app is online again, and from 30 seconds to 5 minutes apart while one
waits. A draft changed since, here or on another device, waits for the person
again, and so does one that is refused. The one the window has open is left out.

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
  this very recipient, else as unverified. Signed by a device that was removed
  from their account since, it has their name and is marked as sent from a
  removed device: who holds that device can sign as it still.
  A device the list last seen does not have is looked for in a newer
  one first; while the users service does not answer, the mail stays on the
  boxes and is shown as "Sender not checked yet", and is judged later.
- Mail that does not open on a device stays on the boxes, and the inbox says
  how many, with details to copy: ids, sizes and keys' numbers, no contents.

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

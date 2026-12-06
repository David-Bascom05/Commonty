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
  member's storage, where it counts against their limit; the hold then drops
  it, once two of the boxes the member named have it (one, if only one is
  named) or one of their devices took it in. A box keeps it sealed in the
  member's space until the app, unlocked, takes it in as a file of its own.
  Until accounts' upload tokens, a box counts mail against a mail budget its
  secrets give per member, and never fills past the fill limit; over either,
  mail waits in the hold.
- Mail is kept in Commonty only. Forwarding to an outside inbox may come later.

## Reading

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
  tells the app which link was clicked and nothing else. Nothing remote is
  ever loaded, so no tracking pixels: images are shown only when they are
  part of the message. Links show their real target and open in the system
  browser only from the app, after a click.
- Attachments are listed with name, type and size, and saved where the
  person picks; never opened by the app.
- Member mail can carry files, sealed whole with the message (25 MB in
  all). The sender keeps a copy, sealed to their own mail key, as sent, on
  all their devices.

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
  space within its budget.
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
- Reading in the app (`app/tauri/src/mail.rs`): what the boxes keep taken in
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

### Fresh account policy at the mail edge

The signed names directory routes addresses; its asynchronous publication is
not permission to send, read or change a mailbox. Each request obtains a fresh
32-byte challenge-bound `/v1/mail-policy` response from the users authority,
verifies its names-key signature and exact identity, operation and challenge,
and discards it after that operation. The authority uses the current signed
account log, `State::access`, and current listed, usable device keys. An unavailable
authority fails closed. This is an online admission decision at the start of an
operation; it does not claim to retract a stream already admitted before a ban.

New member sends, new inbound deliveries and alias changes require content-write
permission. Existing list/get and narrowly scoped download-fetcher/push settings
require read permission until the export deadline. Acknowledgements can remove
retained messages, so require content-management permission. Recovery and key
maintenance remain separate account operations; there is no generic mail
credential-maintenance operation that grants mailbox writes. A deadline denies
reads without itself authorizing deletion; terminal purge is a separate ordered
administrative decision.

External SMTP delivery to an export-only account is refused too, so that channel
cannot keep filling a banned account's storage. A banned Commonty device cannot
use authenticated member delivery to another account. The system does not claim
to identify that person behind an unrelated external email identity: ordinary
external mail to active recipients still follows the existing sender checks.
The receiving sealing key and wake devices come from fresh account authority,
not an older cached directory entry.

Holds periodically check fresh terminal policy and keep an account identity for
that alarm. A signed directory publication also queues durable per-account
purge hints, covering older holds with no subsequent read or delivery; failed
checks retry. Hints alone authorize nothing. A hold deletes only after the
current authority reports terminal `Purged`, persists that terminal marker
before deletion, retries partial cleanup, and prevents a previously admitted
stream from recreating data. No deadline or unavailable policy response can
trigger cleanup of complete messages.

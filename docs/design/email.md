# Email

Status: design, nothing built yet. Mail between members first; sending to
outside addresses later.

## Addresses

- Every member gets `username@commonty.org` when they join. A renamed account
  keeps receiving at its old names, which stay reserved to it for good.
- Aliases: up to 100 per member, at most 10 new a day, each can be switched
  off. An alias always holds a dot (`shop.x7f2@commonty.org`), which a username
  never can, so the two never meet; an alias is never reused, even once
  switched off.
- Mail to an address no one holds, or to a switched-off alias, is refused with
  an ordinary bounce.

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
- The member's boxes take the sealed message from the hold and keep it in the
  member's storage, where it counts against their limit; the hold then drops
  it.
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

## Between members

- No mail servers. The sender's app seals the message to the recipient's key
  and stores it in their inbox through the boxes. Nothing between them can read
  it.

## Notices to members' own inboxes

- At sign-up a member's outside email is added to Cloudflare as a verified
  address; Cloudflare sends its own confirmation, and once clicked the address
  is the member's confirmed email. Invites start the same way: Cloudflare's
  confirmation, then Commonty's invite.
- After that, Commonty emails that address about two things only, through
  Cloudflare, free, from commonty.org: invites, and signing in (a new device
  added to the account). Nothing else for now.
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

Built: nothing.

Not yet:

- Addresses and aliases.
- Receiving, sealing and storing mail.
- Reading in the app.
- Mail between members, and notices to members' own inboxes.
- The proofs.
- Sending to outside addresses, organisation addresses, forwarding: later.

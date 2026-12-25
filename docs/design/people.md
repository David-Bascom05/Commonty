# Friends

Status: draft, 2026-12-25. Nothing is built, and nothing here is decided until
David says yes. "Friends" is a working title.

## What a friend is

Two people who both said yes. It gives four things: they come first wherever
someone is added, one press shares with them, their name and picture show, and
(second step) they can see who is on, if that person turned it on. **It gives no
access.** No file, server or album opens because of it; that takes a grant, as
today (accounts.md, Access).

## Finding people

No list of all users is ever shown, and address books are never uploaded.

- **By exact username.** The device looks in the names log it already holds, so
  nobody is asked. Nothing is offered while typing but people already known.
  The log itself is open by design (accounts.md, Names): a username is public,
  and the app only refuses to be a directory.
- **By a link or its QR code**, `https://commonty.org/friend#<code>`: works once,
  for 24 hours, as decided before. I would keep both. Making it is one yes,
  opening it and pressing Add the other, so it needs no request. It is not an
  invite to Commonty: that stays an admin's.
- **By something shared.** People in the same family, organisation, album or
  server have Add friend beside their name, from records the device holds.
- **By someone both know** (second step). A friend introduces two people, and each
  says yes. Friends' friends are never listed or counted.

## Asking

- Accept, or decline: the asker is not told and sees "Asked" until it runs out
  after 30 days. After a decline, that person's asks are dropped for 90 days.
- Withdraw works until it is answered. Remove takes each off the other's list,
  with no message.
- Block does the same, and drops their asks and invitations unseen; their mail
  goes to Spam. It offers to take them off what you share. In a family or
  organisation both stay members. To them it looks like Remove.
- Limits: 30 asks a month a person, 200 waiting in one inbox. An ask carries
  no message, so a stranger cannot write to anyone through it.
- A stranger sees the username and a coloured initial. Name and picture are for
  friends, and for whoever holds your link.
- Presence ("playing Terraria") is off until turned on, for one friend or for all.
- Who can ask me: anyone with my username (default), only by link, or nobody.

## What is stored where

| Where | What | What it can tell |
|---|---|---|
| The person's own storage, sealed | friends, asks, blocks, the pair's keys | nothing; it syncs like any file |
| The person's inbox on boxes, sealed, each item 4 KiB | asks and answers waiting, 30 days at most | that something came for this account, and when |
| The users Worker | per account, the month its stamps were given; hashes of spent stamps | who may ask, never whom |

- An ask is sealed to the other account's published mail key, with the asker's
  name and signature inside, and sent under a one-off key.
- It is paid with a **stamp**: a blind token, made like the allowance tokens
  (addresses.md), under a key of its own. The Worker cannot tie a spent stamp to
  an account, so asks are limited without anyone learning who asks. No new library.
- An ask carries a **pass**, a key that writes to the asker's inbox only; the
  answer brings one back. Remove and Block cancel it, so the box itself refuses
  what comes after. The list of passes is padded, so it does not count friends.
- A link's secret makes the key of one slot in its maker's inbox. The box takes
  one answer there, then closes it.

**What can still be inferred.** A box sees the network address that wrote to an
inbox, so one that keeps notes could guess pairs. Sharing is different from
friendship: the users Worker already sees who is granted what
(shared-content.md), and the mail Worker which member writes to which. This page
does not change that; it adds no list of friends to it. Sending asks as member
mail would be less work, but would show that Worker every pair.

**Cost a day at Cloudflare**, if everyone asks once a week and is answered.
Boxes carry the rest, and the live feed tells an open app at no request.

| | 100 people | 10,000 people |
|---|---|---|
| Stamps given, once a month each | 3 | 333 |
| Stamps checked, before any batching | 14 | 1,429 |
| Phones woken, at most | 29 | 2,857 |
| Together, of 100,000 a day | 46 (0.05%) | 4,619 (4.6%) |

Each is at most one Worker and one Durable Object request. The rest of the
service passes the free plan near 200 members (cloudflare-budget.md), long
before this does.

## Picking people

One part, `app/web/shared/people`, in place of each app's own field. It shows
friends, then people from shared things, then an exact username, then "Make a
link for somebody without an account" where the thing takes guests (games.md).
The app says who is in already, whether guests may come, and which rights to
offer; it keeps its own PIN step.

| Today | Then |
|---|---|
| Games: a menu, and a separate guest button | the picker |
| Photos albums: a menu of the organisation's people | the picker |
| Organisations and teams; Passwords' emergency access; Mail's To | the picker in place of a typed name |
| Files and Git: shared through an organisation's grants | the same picker, there |
| Pages, Projects, Computers: sharing with people not built | start with it |

## Where it lives

A Friends screen, opened from the account menu on every screen, with a count on
the person's initial while an ask waits. No Home tile: it is not an app to
turn off. A phone says "Someone wants to be your friend", with no name while
locked. The rules and the list are core, since every app uses them (layers.md).

## Young people and families

Commonty does not know ages and should not start asking. So the defaults are
safe for everyone: no directory, no words or picture from strangers, presence
off, no friends of friends. A family's members are offered as friends, never
made so. A parent seeing or approving a child's friends is not in this design.

Guests can be found by exact username and invited again. They cannot have
friends yet: they have no storage to keep a list in.

## First version, and later

1. First: the Friends screen; asking by username, link and QR code; accept,
   decline, withdraw, remove, block; Add friend beside people one shares with;
   the picker in Games and Photos.
2. Next: the picker everywhere else, presence, introductions.
3. Later: guests as friends; hiding the network address from boxes.

Presence waits because it is live: a box carrying it could see which two devices
listen to each other. That needs its own answer first.

## Threats, each to get a test

| Threat | Answer |
|---|---|
| A service or box reads who asked whom | sealed, one length, one-off key, blind stamp |
| Someone asks in another's name | signed by a device the names log lists for that account |
| A friend treated as having access | friendship is never read where a grant is checked |
| A flood of asks | stamps; a full inbox refuses new asks, never answers |
| A link opened by the wrong person, or twice | one answer; its maker is told who, with Remove |
| A declined or blocked person can tell | the asker's screen is the same as for no answer |
| An old answer or ask sent again | each names both accounts and its ask, and counts once |
| The app turns into a directory | the picker names only people known, or an exact match |

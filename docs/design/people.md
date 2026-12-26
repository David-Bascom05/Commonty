# Friends

Status: decided 2026-12-25, being built. The list and what travels between two
people: `core/people`; the inbox on the boxes: `core/storage/net/src/people.rs`; the
stamps: `core/accounts/worker/src/allowance.rs`; on the device: `app/people`; the
screen: `app/web/screens/people`. The picker follows. Asking works once the users
Worker gives stamps and the boxes take asks. Until one of a person's boxes has read
the month's stamp key, the window has no Friends at all (`live` in
`app/people/src/post.rs`); then it is there by itself.

## What it is

A friend is someone who said yes to you, and you to them. Friends come first
wherever someone is added, and one press shares with them. **Being friends gives
no access**: no file, server or album opens by it; that takes a grant, as always
(accounts.md, Access). A game server's owner may choose to show it to friends, who
then join it (games.md, Friends' servers): that choice, for that server, is the grant.

- **Finding someone**: their exact username, looked up on the device in the names
  log it already holds; a link or its QR code (`https://commonty.org/friend#...`),
  which works once and for a day, and whose making is its maker's yes; or Add
  friend beside someone in the same album, server, family or organisation. There
  is no list of all users anywhere, and nothing but people already known is
  offered while typing.
- **Who can ask me**: anyone with my username (default), only by my link, nobody.
- **Asking** carries no message and no picture. Accept or decline. The asker sees
  "Asked" until it is answered or 30 days pass, whether it was declined, dropped or
  never seen. After a decline that person's asks are dropped for 90 days.
- **Remove** takes each off the other's list, with no message. **Block** looks the
  same to them, and drops their asks and their invitations to game servers unseen
  (games.md, Joining). What the person shared themselves stays shared until they
  stop it there.
- Limits: 30 asks a month a person, 200 waiting in one inbox, 1000 friends.
- It lives in the account menu, with a count while an ask waits; no Home tile. No
  ages are asked, so the safe defaults are everyone's.

## How it works

The list is in the owner's own storage, one sealed file for each of their devices,
read together, and syncs like any file. A later choice wins between two devices; nothing received ever counts as
a choice, so a block is never undone by an answer that came at the same time.

An ask is sealed to the other account's published mail key, 4 KiB whatever it
says, with the asker's name and a device's signature inside. It goes to that
person's inbox on the boxes under a key made for it alone, paid with a **stamp**: a
blind token like the allowance tokens (addresses.md), under a key of its own, which
the users Worker cannot tie to the account it gave it to. Each side gives the other
a **pass**, a key that writes to its inbox and does nothing else. Remove and Block
take the pass off the list the box keeps, which is padded, so it counts nobody. A
link opens one slot in its maker's inbox for one answer.
The box tells the person's devices that something came (feed.md) and they read the
inbox then; an open screen that shows friends also looks by itself (test:
`what_a_friend_sends_is_found_on_a_signal_and_by_an_open_screen`).
What a friend shows may be read before the yes it came with: it waits a day for that
(`what_comes_before_the_yes_it_belongs_to_waits_for_it`).

What can still be inferred: a box sees where an item came from. On a shared network
that is an address; over the internet it is the device that connected, so a box that
keeps notes could work out pairs (never what was said). The direct way is tried
first, and the Cloudflare relay never carries an item. The users Worker is asked for
the other's published key, as when a mail is written, and could note that. Usernames are public (accounts.md,
Names); the app only refuses to be a directory.

When stamps are drawn and used is a hint too. A device draws them when an ask finds
it without any, so often just before that ask, and the box that takes it hands the
stamp in within the minute. The users Worker, putting the two times together, could
guess which account asked somebody at which box; not whom, and not for sure. And
whoever may write to a box can tell from its answer whether that person has a friends'
inbox there, though not whether anyone is in it: otherwise a yes that came to the
wrong box would be taken for refused.

## Threats, each with a test

| Threat | Answer |
|---|---|
| A service or box reads who asked whom | sealed, one length, one-off key, blind stamp |
| Someone asks in another's name | signed by a device the names log lists for that account |
| A friend treated as having access | a pass writes one item to an inbox; no grant is ever read from the list. A game server its owner shows to friends is joined by its invite list, like any other |
| A friend learns who the other friends are | a server shown to friends has none of them on its list until they join |
| A box that has yet to hear of a pass or a link ends a friendship | it only says it does not know that key; the yes waits, and is over when the ask or link would be |
| A flood of asks | stamps; a full inbox refuses new asks, never answers |
| A link opened by the wrong person, or twice | one answer; its maker is told who, with Remove |
| Someone declined or blocked can tell | the asker's screen is the same as for no answer |
| An old answer or ask sent again | each names both accounts and its ask, and counts once |
| The app turns into a directory | the picker names people already known, or an exact match |

Later: who is on and what they play (a box carrying it could see which devices
listen to each other), introductions, guests as friends (they have no storage for
a list), names and pictures of friends. A block leaves shared albums as they are:
one comes from a family or organisation both are in, and holds everybody's photos.

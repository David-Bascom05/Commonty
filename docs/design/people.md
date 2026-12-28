# Friends

Status: decided 2026-12-25, being built. The list and what travels between two
people: `core/people`; the inbox on the boxes: `core/storage/net/src/people.rs`; the
stamps: `core/accounts/worker/src/allowance.rs`; on the device: `app/people`; the
screen: `app/web/screens/people`; picking a person: `app/web/shared/people` (Games'
invites and adding someone to an organisation). Asking works once the users Worker gives stamps and the boxes take asks. Until one of a person's boxes has read
the month's stamp key, the window has no Friends at all (`live` in
`app/people/src/post.rs`), and Docs leaves out the guides that say `needs: friends`
and what links to them; then it is there by itself (tests:
`nothing_of_friends_shows_until_an_ask_can_be_taken`, and the walk's FriendsNotLive steps).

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
- The way in is plain (asked for twice by the owner, 2026-12-26): a tile on Home and
  the account menu, both with a count while an ask waits; Friends' servers in Games,
  there before any friend shows one; and Home's search, which names friends by any
  part of their name and anybody else only by their whole username. The tile is no
  app: Settings, Apps does not turn it off, and it is moved like the others.
- No ages are asked, so the safe defaults are everyone's.

## Names and pictures

A person may set a name and a picture that their friends see. There is neither until
they set it, and nobody but friends is ever told: not who asks, not who opens a link.
Each friend is told in a sealed item like any other, when it changes and again once a
week, and everything is taken away the same way (tests:
`a_name_and_picture_show_to_friends_alone_and_only_once_set`,
`another_devices_name_is_told_and_a_damaged_file_stops_nothing_else`).

- The name stands beside the username, never in its place: anyone can call themself
  anything. What asks before something is done names the username.
- The picture is made on the device: the middle of the chosen one, 96 by 96, at most
  2700 bytes of JPEG, so it fits one item with the name. Where it was taken and
  whatever else stood beside it is left out, and a friend's device takes only one
  that is so (`core/people/src/face.rs`).
- Kept in the person's own storage, `.commonty/people-faces/`, one sealed file for
  each of their devices: what they set, what each friend was last told, and what
  friends show. What a friend showed goes when the friendship ends, and when
  they have not said it for 30 days.

## Told outside the window

Three things are said as notifications ([notifications.md](notifications.md)), each with a
switch on the Friends page, for this device (`app/people/src/news.rs`, `app/tauri/src/news.rs`):

- somebody asks to be a friend: opens Friends, and goes again once it is answered or taken back;
- a friend put this person on the invite list of their game server: opens the server's page.
  Not said to who joined it themselves from Friends' servers;
- a friend shared an album with this person: opens the album.

What this device had at the unlock is not news. What came while the app was locked or closed
is: the inbox is read only unlocked, so it is whatever the first look at the boxes adds. On a
device just signed in nothing of that look is news. Of albums, Photos' own list on the device
says which it had. Nothing is kept for any of it. An invitation or an album from anybody who is
no friend is never said: whoever knows a username can put it on their server's list, under a
name they choose. Tests: `what_comes_is_told_once_and_a_strangers_server_never`,
`an_album_shared_with_somebody_is_new_to_them_once`.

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

A box keeps what is said for 30 days, so a yes or an end can go unread, or never leave
a device that is off. So a friend is told that nothing is shown to them too, once a month;
a device that did not read its inbox for about as long says it at once. Where the
friendship is over no box knows that key, and after another 30 days, as for a yes, it
is over here too. Those 30 days count from the first box that said so, not from the
message's date, and it takes a box that says so again: a device that was off asks before
it ends anything (`a_device_back_after_one_unknown_answer_asks_again_before_it_ends_a_friendship`).
What no box takes holds up nothing for anybody else, and the page does not speak of it: it
says that something waits for a box only while none can be reached
(`what_waits_is_said_to_wait_for_a_box_only_without_one`).
The old name and picture are gone after 30 days
(`a_device_off_for_longer_than_a_box_keeps_an_end_still_learns_of_it`,
`a_yes_nobody_read_leaves_no_friend_on_one_side`,
`an_end_that_never_left_its_device_is_learned_all_the_same`). An opened link has no key to try:
it counts for 61 days, when no answer can come any more
(`a_link_opened_and_never_answered_leaves_no_friend_on_one_side`).

What can still be inferred: a box sees where an item came from. On a shared network
that is an address; over the internet it is the device that connected, so a box that
keeps notes could work out pairs (never what was said). The direct way is tried
first, and the Cloudflare relay never carries an item. Usernames are public (accounts.md,
Names); the app only refuses to be a directory.

The users Worker gives out the published key an item is sealed to, as when a mail is
written, and could note who asked for whose. It is asked when somebody asks or answers, so
it can still work out who became friends with whom, and about when. It is not asked at
each message after that: the key is kept, sealed, in this person's list, until the
friendship ends. It is asked for again once when no box knew the pass a message came with, and when a device
was taken off that account or its recovery key moved, from the day that is asked: the key moves
then, or whenever another of their devices next syncs, which nothing tells. So it is asked for before each message
until as many newer keys came as removals were asked, one called off among them: it may have moved the key too
(`a_removal_called_off_does_not_pass_for_the_next_one`). Without an answer the message waits, for however long: a
device taken off may have the key read last, so that one is never used unasked, and what was sealed to it and has
not gone is sealed anew (`a_key_that_may_have_moved_is_never_used_unasked`,
`without_an_answer_a_message_waits_for_the_newest_key_and_goes_by_itself`,
`what_waits_for_a_box_goes_under_the_newest_key`). A box may have taken what was sealed before, and its
answer been lost. So before an ask or an answer to a link goes sealed anew, the boxes are asked what they hold from the key
it is written with: one that has it already is enough, and is no refusal, though the box would call the link used and
the ask changed. An ask taken back is taken back at every box that has
it, since its stamp counts at one of them. Where another device of the same person changed it first, a second change is over at once
(`an_ask_taken_back_on_another_device_already_is_done_with`). A box says what it holds as hashes, to that key alone (`an_answer_a_box_has_already_ends_no_friendship_when_their_key_moves`,
`an_ask_a_box_has_already_is_not_changed_when_their_key_moves`). For a friend who had taken one off before the first message, two
under one new key, or one with the recovery key, whose asks are not counted anywhere, or who has replaced that key,
with which the count begins again, that number is never reached and the users service goes on being asked. It can
then see that this friendship goes on, and when something is sent (`a_friends_key_is_asked_for_once_and_again_only_when_it_may_have_changed`,
`a_friends_new_key_is_used_while_the_removal_is_only_asked_for`, `a_friends_new_key_is_used_however_late_it_comes`).
For every other friend it does not see that a
friendship goes on or, by itself, that it ended. That it reads the names log anew before a message names nobody.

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
| A box that has yet to hear of a pass or a link ends a friendship | it only says it does not know that key; the yes waits, and is over when a box still says so 30 days after the first time, or when the link would be |
| A friend's picture harms the device that shows it | one size, one kind, nothing beside it; drawn by the window like any picture |
| A friend calls themself like another | the username always stands with the name |
| A flood of asks | stamps; a full inbox refuses new asks, never answers |
| A link opened by the wrong person, or twice | one answer; its maker is told who, with Remove |
| Someone declined or blocked can tell | the asker's screen is the same as for no answer |
| An old answer or ask sent again | each names both accounts and its ask, and counts once |
| The app turns into a directory | the picker names people already known, or an exact match |

Later: who is on and what they play (a box carrying it could see which devices
listen to each other), introductions, guests as friends (they have no storage for
a list). A block leaves shared albums as they are:
one comes from a family or organisation both are in, and holds everybody's photos.

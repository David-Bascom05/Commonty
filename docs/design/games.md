# Game servers

Status: designed 2026-12-08 (David, in conversation); the open questions
were decided 2026-12-19 (Decided 2026-12-19, near the end). What is built is
listed in Built and not yet.

This page covers members running dedicated game servers for themselves and
the people they play with: picking a game from a library, starting its
server, inviting players, mods, worlds and the day-to-day running of it. A
game server is a kind of remote computer (compute.md): it uses the same VM,
placement, allowance, storage and private network. Guests, a new kind of
account for people who only join things, are defined here and in
accounts.md (Access). The old system's games (a library of 111 games from
Pelican eggs, one VM per server, the ribbon page) are the prior art; their
look and logic are ported, nothing of their runtime is carried.

## Goals

- A member picks a game, presses Start, and has a server their friends can
  join, with no router settings, no ports and no command line.
- The library opens instantly and stays instant: the old Games page's look
  and its speed, in the app.
- A server runs on any box with room, the member's own first; a member may
  run as much as all the hardware they added, anywhere (compute.md,
  Allowance).
- Nobody reaches a server they were not invited to. Someone invited can be
  cut off at once.
- Worlds are never lost: every backup is kept with history, and an old world
  can always be brought back.
- $0 spend: nothing here needs a paid service.

## Shape

- A game server is a remote computer with a game recipe on it: its own VM
  (compute.md, Isolation and abuse), placed like any other (Where things
  run), drawing from the same allowance (Allowance). It is never called an
  "instance".
- The VM image is one for every game: a small Linux with the runtimes the
  recipes reach for (SteamCMD, .NET, Mono, a JRE, Python, Wine) and the
  runner, which installs, configures, runs and stops the game and speaks to
  it (console, RCON, backups).
- The game's files are the VM's own disk. The world is kept apart from them,
  in storage (Worlds), so a rebuild, an update or a move never touches it.
- A server can run on any box with room, the box picked by placement. Its
  address does not change when it moves (Joining).

## Joining

Decided 2026-12-08 (David): players connect only through Commonty's private
network (compute.md, Networking). There are no public servers and no ports
opened on any router.

- Each server has its own address on the network,
  `<server>.<member>.internal`, and every game keeps its normal ports. Two
  servers of one game on one box need no port juggling: each has its own
  address. (The old system's fixed-port rule, one Satisfactory a box, goes
  away.)
- A player joins with the Commonty app running and its network on, then
  types the address into the game. The server page shows the address and
  port with a copy button, and a game's own "how to join" line where it
  needs one (Satisfactory's Server Manager, Valheim's "Join IP").
  While the network is off for other programs on this device, its switch stands
  there too; the owner also has the password players type, to send along.
- Who can reach a server: its owner, the members and guests the owner
  invited to it, and the people the owner shares it with through an
  organisation's grants. The network refuses everyone else; but for friends
  the owner shows it to (Friends' servers), nobody else
  on Commonty sees that it exists.
- A server of someone the person blocked (people.md) is not listed in Games,
  whether they were invited before the block or after; unblocked, it is there
  again. One they lent memory to stays listed, so it can be taken back. The owner is
  not told, and the invite list is as it was.
- Invitations from people who aren't friends (people.md) are asked about first:
  the server stands under Invitations in Games, with its name and whose it is,
  until the person presses Join (`app/device/src/privnet.rs`, `LetIn`), and Home
  says that it waits (`tests/window/states/home.mjs`). A yes counts on all the person's
  devices, and for that server until its owner is blocked: unblocked, they are
  asked about anew. Lending a server memory is a yes. A guest said yes by
  opening the link. Nobody is asked about their own servers, nor about those of
  an organisation they founded or accepted (accounts.md, Organisations); about
  another organisation's they are asked as about anybody's. When a friendship ends,
  the friend's servers are asked about as anybody's. Tests:
  `an_invitation_is_asked_about_first`,
  `a_strangers_server_is_joined_after_a_yes_and_a_friends_at_once`.
- A member is invited by their exact username, typed, or with one tap if
  they are on another server of the owner's: no screen lists the members
  (test: `the_page_is_never_given_the_list_of_members`).
- Stop and Restart on a server's page name who is still playing and wait for
  an answer; with nobody on they go at once.
- A new server starts with its owner alone: its name is the one its owner
  types when making it, else the game's, with a random ending
  (`friday-night-3fa9c1`), so no invite list or guest's grant made
  before can be its own, whether or not this device holds it yet (tests:
  `with_no_lists_a_new_server_has_its_owner_alone` and the three by it).
- An organisation's servers use the organisation's grants (decided
  2026-12-19, David): Read on the ladder (accounts.md, Access) is a place
  to join, as an invited member's; Manage is a manager's place: settings,
  console, logs, start and stop. Deleting and the passwords stay the
  owner's.
- Joining from inside the game wakes an asleep server (Where they run): the
  player types the address as usual, and the first try may time out while
  it boots.
- The network's relay is boxes, not Cloudflare (compute.md, Networking), so
  game traffic stays off Cloudflare's terms. A guest's device is served by
  our relays (How a guest's device reaches its server); the host box's own
  check of the guest's key keeps it to its servers.

## Friends' servers

Nobody's server shows to anyone unless its owner chooses so, for that server.
The rules: `core/people/src/servers.rs`; on the device: `app/people/src/servers.rs`.

- **Show to friends** is a switch on the server's page, off for every new
  server. While it is on, the owner's friends (people.md) see the server's name,
  its game and whose it is in Games, under Friends' servers. That part is there
  before any is shown, with the way to add a friend. They do not see
  whether it runs, who plays or who else may join.
- **Join** there asks the owner's devices, which put that friend on the
  server's invite list without the owner doing anything. From then on it is
  among the friend's My servers, as if invited by username. It waits for one of
  the owner's devices to be on, once: the list is signed by a device of the
  owner, and no box is given the right to add to it. That device hands it to its
  box as it signs it. A server's first list waits until none made on another
  device can be on its way: a minute after the app followed a box and saw the
  server, so most first joins wait for nothing.
- Friends are not put on the list when the switch is turned on. Everyone on the
  list, and the box, can read it, so each friend would learn who the owner's
  other friends are. Who joins is known to those who play there, and that is
  their choice.
- Turning it off, deleting the server, removing or blocking the friend, or
  being removed by them takes everyone let in this way off the list again; who
  was invited by username, or made a manager, stays. Turned on again it is a new
  showing: an old wish to join opens nothing.
- Someone the owner takes off under Who can join is not let in again by the
  same showing, and no longer sees the server.
- It travels between the two as anything between friends does: sealed, one
  length, through the inbox on the boxes (people.md). At most 16 servers are
  shown at once. A friend is told again each week, since a box keeps an item for
  30 days, and what was said longer ago than that is not shown.
- The box goes by the newest list, whole, so of two that the owner's devices
  sign without knowing of each other the later wins. Each device therefore keeps
  what it changed on a list, and which lists it knew of then, in a file of its own
  (`.commonty/people-lists/`, sealed as every file). A device that finds the newest
  list made without knowing of a change makes that change on it and signs again: a
  removal always, somebody let in or made a manager unless a removal says otherwise
  (`app/device/src/invites.rs`).
- Of a list signed by an app from before these notes, or whose note has not
  arrived, nobody can say whether whom it lacks was taken off. Nobody is let in
  again past it: until the note is here, or the owner invites them. Whom it has on
  it though they were taken off before goes after ten minutes, the time its note
  has to come. So an owner who lets somebody in again does so with a current app.
- Of its own changes to one server's list a device keeps 64. The first to go says
  nothing any more, then one that lets somebody in; a removal goes last.
- A deleted server's end is noted there too, and a first list says that it is one
  where the notes know of an earlier server of that name. Who was let in without
  knowing of that was let in on the earlier one, and is not on the new one's list.
  A removal counts all the same.

## Guests

Decided 2026-12-08 (David): a guest membership for people doing guest
things, joining games and such. It is a general account kind, the third
beside person and organisation (accounts.md, Access), not a games-only
hack: Git's guests use it later (git.md, Who may post).

- A member invites a guest by link to particular things: one game server, or
  several. The link opens the app's sign-up as a guest (or, for someone
  already a guest, adds the server to what they reach). No admin approves a
  guest invite.
- A guest has a username, a display name and a way in, a passkey or the
  app's device key, made at sign-up. No password, no recovery key, no
  email; a lost device means a new invite.
- Decided 2026-12-09 (David): the username is a normal one, from the same
  names log and namespace as members' (accounts.md, Names): unique, never
  freed, searchable, so friends find a guest and invite them again. It is
  linked to no email: a guest has no @commonty.org mailbox, and the mail
  Worker refuses mail to and from a guest's names. The member's invite is
  enough to take one; no admin approves it.
- No caps on guests (decided 2026-12-19, David): a member invites as many
  guests as they like, with no limit on live guests, open invites or guest
  accounts made over time. A removed member's open guest invites go with
  them.
- An invite holds no name: a username is taken only when someone completes
  guest sign-up (the guest's claim in the names log), and from then on it
  is held for good (decided 2026-12-19, David). Sign-ups are paced against
  scripted squatting: so many an hour through one member's links and from
  one source, counted in the users Worker's memory only and gone with the
  hour; no address is stored, on disk or anywhere else. A member's count
  is spent only by sign-ups that are taken; tries that fail count against
  their source and the guest key.
- A guest has no storage, no mail, no Files, Photos or Git, and creates
  nothing: no servers, organisations, repositories or sites. A guest cannot
  invite anyone or chip in (Chip in).
- What a guest sees: the servers they were invited to, each with its
  address, whether it is up, who else plays, and which mods to install. Not
  its settings, console or logs (a game writes passwords and what players
  type into its log).
- A guest invited by several members holds one account, and reaches each
  thing only through that thing's invite.
- Revoking is instant: the inviter, or anyone with Manage over the server,
  takes a guest off it, and from that moment the network refuses them, the
  game's own whitelist drops them, and the runner kicks them if they are
  playing (Players and access). Removing a guest's last invite leaves an
  account that reaches nothing, and it stays: a guest account closes only
  when the guest closes it or an admin removes it (decided 2026-12-09,
  David). Either way its names stay held.
- A guest becomes a member only by an ordinary member invite, signed by an
  admin; the guest account then becomes a person account, keeping its
  name and ways in.
- An admin can remove any guest, as any account (accounts.md, Ownership and
  moderation). Abuse by a guest is attributed to the guest, and their
  inviter is told.
- The link carries a secret; the invite record keeps only the public key
  the secret makes. Accepting is a signature by that key over the guest's
  own key, so the record alone grants nothing and an accept seen by
  someone else cannot be replayed under another key. A link works once,
  for 7 days.
- The link is `https://<domain>/guest#<code>`: 128 random bits and a check
  byte in the invite code's letters, after the `#`, which no browser sends.
  The key of the link is the names log's guest invite, the guestbook's
  invite, and the new guest's account key. The member's app shows the link
  once with a Copy button and keeps nothing of it; the guest's app keeps
  nothing of it either once the server is taken. The link is pasted into
  the app's Join screen (or Games, for someone already a guest).
- Proved, in the model (`proofs/model/Accounts/Guests.lean`): a guest's
  step adds no thing, invite or chip-in, and grants only itself; accepting
  needs the link's secret, and the record alone changes nothing; after a
  revoke the guest does not reach the thing, and stays out until they take
  a new link to it; every grant was made by a member, to a non-member;
  usernames are one namespace whose names stay with their holder, so a
  member never takes a guest's name; an invite holds no name; every guest
  holds one; no admin is
  asked; a removed member's links grant nothing; and only the guest's own close or an admin's remove
  ends a guest account. The names log's code is proved too
  (`proofs/code/README.md`, log).

## How a guest's device reaches its server

Agreed 2026-12-26. Of the parts, in the order at the end, the ports rule, the
ledger a server, the relays and "my servers" are built, in the boxes, the
Workers and the app; the others are not yet. A guest's device gets one server's game ports
and what its page shows, for as long as the owner lets it, and nothing else
of the fleet.

What a guest's key may reach:

- At the box its server runs on: packets to and from that server's join
  ports, and three asks about that server (`status`, `players`, `mods`:
  the access table's `Join`). Storage, the feed, computers, other servers,
  the console and the settings refuse it, as they do now
  (`only_network`, `game.rs` `needs`).
- The join ports are the catalogue's ports of that game, TCP and UDP, less
  the ones an admin uses (RCON, telnet, web admin, remote API, metrics,
  shutdown), which the catalogue names as closed. A port name that is
  neither is a failing test, so a new game's port is never open unread. A
  game that speaks RCON on its own port, as Source games do, is open there
  for UDP, which is what they play over, and closed for TCP. The engine before
  it (`hlds_run`, `svends_run`: the two custom HLDS games and Sven Co-op)
  takes admin commands over UDP there, so its password is a setting of ours,
  made strong for a new server and given to the game at its start. While the
  one the running game was given is weak or missing, all ports are closed to
  guests; while the one in its settings is, the Players tab says why in place
  of "Invite a guest" (`Game::guests_closed`). A password the owner puts in a config file of the
  game's own, or types into its console, is not seen. The VM itself has no firewall (`core/games/guest.nix`): the box's router
  holds the rule, `rules::guest_may`, for a guest's node only. Members keep
  what they reach.
- A packet from a guest is taken when it is TCP or UDP to an open port, and
  one to a guest when it is from an open port, so a server cannot reach
  into a guest's device either. A first fragment must hold its ports; later
  fragments pass, as they are nothing without the first. Everything else is
  dropped, ping too.
- The games service tells the router each server's open ports every half
  minute (`attach::open`, a line of its own on the attach socket). A server
  whose ports the router does not know is closed to guests, never open. A port a mod opens by itself (a web
  map, voice chat) is closed to guests until the catalogue names it.
- At any box, one more ask: "my servers".

"My servers":

- `core/storage/net/src/my_servers.rs`. The guest's device sends its
  account's chain and, just after it took an invite, the signed record of
  that server's guests the accept was answered with. The box takes both as
  records (`Keeper::take`, the checks every record gets) and passes them to
  the other boxes, so the server's own box knows the device before it
  connects. It takes a chain only from a device that chain lists, and only a
  guest's; of the records, only those of a server's guests, four at most.
- The answer names only servers the guest reaches now, by the rule the
  networks are made with (`records::networks`). For each: the controller's
  signed placement, the server's address and the device's own on that
  network. Beside them the relays of the fleet that passed their check, as
  their boxes signed them: a box sits on any of them and does not say which
  (transport.md), so the server's own box's record would not be enough. No
  home address, no users log, no ledger, no other guest's chain. A guest who
  reaches nothing is answered with an empty list, the same as a stranger.
- A device already on a server's network asks that server's box on
  `commonty/game/1` (`{"servers": {"chain", "records"}}`), directly or
  through our relays. Any other (new, or its server moved) sends the same to
  any box as a signed frame (`Op::Servers`), its answer sealed to a one-time
  key in it, so whoever carries it reads neither a server nor a relay.
- The device (`app/device/src/my_servers.rs`) checks the placement's
  signature and time, its box against the signed boxes list, and that both
  addresses are those the names make: the box's word is only whether an IPv4
  address is this node's or a namesake's. It makes its network of those two
  nodes alone (`Keeper::set_given`), and takes the fleet's relays from the
  answer, for no box gives a guest the reach book. A server its own records
  lack is listed too: the answer to an accept can be lost, and boxes hold
  grants only as the names key signed them.
- It asks after an accept and a leave, when a connection to a server's box
  ends or its page is not answered (at most every 15 minutes), and twice a
  day (a placement lasts 36 hours), so a server that moved is found. The
  server's own box first, then up to three others by frame; while none
  answers, from every two minutes to every two hours.
- A server is off the list once its own box, or two boxes, answer without
  it: one that is behind empties no list. The last answer is kept on the
  device, so the list and the networks are there at the next start.
- First contact, while no box knows the device: through the storage
  Worker's relay, which passes this one ask and nothing else for a key that
  is no member's. The chain in it must be at a root in force in the users
  Worker's signed roots table (its `guests`, apart from the members, whom
  storage serves) and list the key that signed. At most 20 a day a device
  and 100 a day for all guests at each box (`RELAY_GUEST`,
  `RELAY_GUESTS_BOX`), counted apart from members' budgets, so guests cannot
  spend theirs; a device refused at one box asks another. After that the
  device reaches the boxes through our relays.

The ledger:

- One signed record a server beside the one for all (`{thing, version,
  grants}`, `guestbook::ServerGuests`, names key, a higher version replaces a
  lower): no limit of 150 grants for the whole fleet, and a guest's accept or
  leave is answered with that one server's record, never the whole ledger;
  the feed sends a guest's device no more either. So a guest's device can read the names and keys
  of the guests of a server it was invited to, whom its page shows playing,
  and of no other. One server's record holds about 250 guests; the accept
  past that is refused with the reason, a revoke never.
- A server's record carries the whole ledger's version of when its guests
  last changed, so of the two the higher version is the newer word on that
  server, whichever came first (`kept::guests_now`), and boxes of two
  releases agree on who was removed. The record of a server whose last guest
  left stays, empty.
- Members' devices read and offer both, for boxes of an earlier release know
  only the whole one. It goes once no box or app needs it.
- A guest taken off a server is off its network at once; their own app
  stops listing it with its next ask, which the ended connection brings on.

The relays:

- No pass any more. A guest's device shows its own account's chain, as a
  member's does. A relay serves it while the records its box holds have it
  on some game server's network (`records::networks`: the grant, the
  inviter still a member who may invite there, the guest not removed). A
  relay with no log or no ledger serves no guest. The inviter's device need
  not be on. The box keeps the chain it is shown and passes it on, so the
  server's own box knows the device (`relay_gate.rs`, `BoxGuests`).
- A relay cannot hold a guest to one box (iroh forwards to any key); each
  box's own check does. What a guest gains at another box is a refused
  connection. The byte rate a key is the members'.

Taking it back:

- A revoke, a leave, the inviter's removal and the loss of their right to
  invite all end the same way: the guest is on no network of that server.
  The box that hears it drops the next packet, closes the open connection
  within a tenth of a second (`follow_records`), refuses the asks, and has
  the runner kick the player. A relay closes the key at its next sweep, two
  seconds at most, if it was the guest's last server.
- The device that revokes brings the record to the server's own box
  (`{"guests":<record>}` on the game protocol, answered with the number of
  the record the box holds; only to a device that may invite there) while
  the feed takes it to the others. The page says "Removed" only once that
  box holds it; until then the guest's row says that the server has not
  heard yet. The device keeps whom it took off and asks again, 15 seconds
  to 10 minutes apart and at once when the page is opened, also after the
  app was closed (`taken_off.rs`). The step itself never waits for the box.
- A box that missed it learns it from any box it links to, and reads the
  ledger itself when it starts, when the users service answers again after
  it did not, and every six hours (`network.rs`, `feed_own`). It asks the
  users Worker (`POST /v1/guests/box`), signing with its key and showing its
  entry in the storage Worker's signed boxes list, which must be in the list
  as it is now: a box taken out of the fleet reads nothing. The names key's
  signature is checked at the box, as of every record.
  A box that is cut off from everything keeps a guest who is on its own
  home network until then.
- The names a guest once saw and the address of a server stay known to
  them; the address leads nowhere.

Proved, when built (`proofs/model`): a guest's packet is taken only to an
open port of a server that grants it now, and none after a revoke
(`Network/Admission.lean`); a relay admits a guest only while the ledger
grants it something, and after a sweep serves none it does not
(`Transport/Trust.lean`, in place of the pass).

The invite link, the friend link and the add-device link
(`https://<domain>/guest#`, `/friend#` and `/add#<code>`) open the app: on
Android by themselves, on Linux and Windows by the button of the web page
they lead to (`commonty://guest#<code>`, which the installed package takes;
an AppImage installs nothing, so there the link is pasted). macOS: with the
Mac app. Opening fills the link in on the right screen; the person presses
the button. A running app is handed the link by the second start
(`instance.rs`), and one that comes while the app is locked waits for the
unlock. The page never sends what is after the `#`, and the app takes
exactly these three (core's `opened`), so a repository's address
(`commonty://<user>/<repo>`) stays what it is.

Order: the ports rule (a box part); the ledger a server; "my servers" and
the relays (box, both Workers); the app; the link. Guests reach a server
only once the boxes have the release with all box parts, and the app says so
until then.

## The catalogue

Decided 2026-12-08 (David).

- The recipes are Pelican's eggs (MIT): each egg names a game's install
  script, startup line, stop command, ready line, settings and the config
  files it rewrites. The catalogue is made from a pinned commit of the
  eggs by a script run by hand, with the result committed: which games,
  their recipes, their settings, their Steam ids and whether Steam has a
  cover for each.
- Steam games install and update through SteamCMD, signed in anonymously.
  Each server has an "update on start" toggle, off by default.
- Games whose server needs an owned copy: the member signs in to Steam for
  that server, in its console (Steam Guard included), so the password goes
  to that server's VM only and is never kept by Commonty. The page says
  plainly that the box running it could see the sign-in, and suggests My
  hardware only (compute.md, Where things run).
- The library shows each game by its Steam store id: the game's own id
  (not the dedicated server's), its name and its 600x900 library cover.
  Games with no store id (Minecraft and its loaders, Veloren, Xonotic) show
  their name on a coloured tile.
- Windows-only servers run under Wine, with a `proton` stand-in for eggs
  that ask for Proton, and a virtual display where they want one. The
  library marks them ("Windows server, via Wine").
- Each game carries what it needs: memory and cores from its class (Light,
  Medium, Heavy, with each game's realistic figure: Terraria and Factorio
  under 2 GB, Minecraft vanilla 2 to 4, Valheim 3 to 4, modded Minecraft
  6 to 10, Satisfactory 8 growing to 12 to 16), and disk from Steam's
  depot sizes. The member can give a server more.
- Custom servers: a member can start a server from an egg of their own
  (pasted or dropped onto the library) or from a Dockerfile, built as a
  site's is (compute.md, Sites). They run in the same VM, with the same
  console, worlds and access.
- Each game carries a new server's auto-stop and backup period: on, after
  15 minutes empty, and a backup every 15 minutes, for every game but ARK's
  two, which stop after 30 minutes as they take many minutes to start. The
  owner changes both per server.
- The settings form is made from the egg's variables: the four every game
  has first (server name, password, players, world), then "More settings".
  A choice list where the egg has one, a number where it wants one, yes and
  no for a switch. A password whose egg default is not empty is replaced
  with a random one unless the member sets their own: the egg is public, so
  its default is too. Every credential setting (by its name, label or
  description) gets the same: an egg default or a common password
  (changeme, admin...) is never kept, and a member cannot choose one; only
  an empty join password stays, as no password. Tokens and keys the member
  must bring (a Steam game server login token, an API key, the Steam
  sign-in) are never made up and start empty. All of them show as
  passwords, to the owner only. Settings change from the server page; a running
  server restarts for them, its world kept.
- The owner changes a server's size there too: cores, memory and disk. The
  disk only grows, and a running server restarts at the new size. The
  choices start at what the game needs.
- The catalogue is bundled in the app, so the library never waits on the
  network (The Games screen). A new catalogue arrives with an app update.
  Covers are not bundled (decided 2026-12-19, David): the app fetches them
  from Steam when they are shown.
- Each game in the catalogue carries its auto-stop default: on or off, and
  how long empty before it stops, and its backup interval (Where they run).

## Worlds

Decided 2026-12-08 (David): worlds are stored in storage with version
history. Decided 2026-12-19 (David): Commonty's periodic step is a world
backup, never called a save; the game's own autosave is the game's, set in
its config like any other setting.

- A server's world is the set of folders its game saves in, named per game
  in the catalogue (Minecraft's `world/`, Valheim's `worlds_local/`,
  Satisfactory's `SaveGames/`). For a game without such folders in the
  catalogue it is every file that its install did not put there or that has
  changed since (`core/games/runner/src/shipped.rs`): the runner notes each
  file's size and time of last change when the install ends. In doubt a
  file is in the backup, and a server installed before there was such a note
  is backed up whole. What an install fetched is noted when it ends, well or
  not, before the game can run, so what is made while playing after a failed
  one is the world's and what that one fetched is not. Folders only tools
  write to (Steam's and the like) are left out; when the server has files of
  its own there, its console names them.
  Of Wine's folder only Windows itself is left out, not what lies in a user's
  AppData, Documents or Saved Games: some games keep their world there.
- A backup also holds the server's mods and the settings files its recipe
  names. A roll back puts those back only where they are missing: it takes no
  mod away and changes none, on or off, whatever its version.
- A backup of more than 2 GB is handed out, and so kept in storage, without its
  mods' files, with a list of them (name, source, version) in it; the Worlds
  tab says "without mods". Where the world and settings alone are more than
  that, it stays on the server, and the Worlds tab says so.
- After each backup the owner's app takes it from the box into the owner's
  storage, encrypted like any file, keeping history (storage.md, History):
  every backup a version of `.commonty/games/<server id>/world.zip`, changed
  chunks only, beside `worlds.json`, which says which backup each version
  is. It counts against the owner's storage limit. The app does it whenever
  it runs, on any of the owner's devices; each backup is taken once.
- Backups run periodically, at an interval set per server (15 minutes by
  default), and on "Back up now" on the server page: the runner asks the
  game to save first (its save command through the console or RCON),
  waits for it to finish, then copies.
- A backup without the game's world (nothing in the first folder it names,
  nothing but mods and settings files for a game without such folders) is
  none: it fails, the server's page says so, asleep or not, and an empty one
  of before is neither listed nor put back.
- Project Zomboid names its world's folder after `-servername`: a new name in
  the app changes only what is shown there. Its rules and mod list are in the
  backup with the world, and so is which world was played: put on another
  server, that one is played there, whatever that server's name. Rules without
  a world are no backup. What a server without a world had of its own is kept
  beside what is put back, in a folder ending in `.before-` and a number.
- Roll back: pick any backup of the world; the server stops, the world is
  put back, and it starts again. A roll back brings back exactly the old
  world, and no folder is emptied for it (`core/games/runner/src/exchange.rs`):
  1. the world as it is now becomes a backup, read to its end against the
     world; no backup goes until step 5 is done;
  2. what the old world takes the place of is moved aside, under
     `.commonty/world-before` on the same disk;
  3. the old world is put in, and every file of it read back from the disk;
  4. the game starts with it;
  5. once it has been up for a minute, or is stopped or saved while running,
     what was moved aside goes.
  Anything that fails before step 5 moves the world from before back, and the
  server plays that one: a file that does not read, a game that does not start
  or ends within that minute (the Worlds section says so), and a power cut
  before every file was in. One after that starts the game with the old world
  again. So the disk needs room for the backup and for both worlds; without it
  nothing is touched, and the page says how much larger the disk must be.
  For a game whose world folders the catalogue does not name, the backup's
  files take their places and files made since stay beside them. Don't Starve
  Together, Stationeers and Foundry keep numbered saves: their save folders are
  moved aside whole, as named ones are, while their backups hold all the server
  has of its own (mods put in by hand, a token). Nothing goes that the backup
  of step 1 does not hold: beside named world folders a file that is here
  stays, and one of the install's that makes way is kept in a file ending in
  `.before-` and a number.
  Files come back with the times they had, as some games start with the save
  written last; a backup that was in the owner's storage carries no times.
  Which save Stationeers and Foundry start with has not been tried on a real
  server.
- Keep old worlds: a new world, or deleting the server, keeps the old world
  on the Worlds section; any kept world starts a new server, or replaces a
  server's current one.
- Download a world, or upload one (a world from another host), on the same
  section. The owner chooses or drops the world's folder, its files, a zip or
  another host's own backup (`.tar.gz`), of at most 2 GB (what a box takes
  back); the page says for each game which files those are and where the game
  keeps them. The app lays the world's files where the server reads them, keeps it as a
  version once the server has it, and puts it on as a roll back does, so
  the world it replaces stays. Each game's world is known by files only that
  game writes, so files of something else, or of another game, are refused;
  one that needs another setting says which. Only the world is taken: not
  the other host's settings, passwords or mods. A name that climbs out
  refuses the whole zip.
  - Minecraft Java: the folder with `level.dat`, and Paper's `_nether` and
    `_the_end` beside it. Bedrock: the one with `level.dat` and `db`, or an
    `.mcworld`.
  - Valheim: the folder named as the server's world, or its `.db` and `.fwl`
    from before 1.0. Terraria and tModLoader: the world's file, which takes
    the name of the server's.
  - Factorio: the save's own zip, or one that holds it.
  - ARK (both): the map's file with its players and tribes; the server must
    play that map.
  - Rust: the map's save with its players; the server must have its size and
    seed. A save from before the last forced wipe is not read by the game.
  - Enshrouded: the world's files, renamed as a dedicated server's.
  - Palworld and 7 Days to Die: put where the server's newest backup has its
    own world, so it needs a backup first. 7 Days to Die: only a world on the
    map the server plays. In Palworld the player who hosted a world from
    their own computer begins anew.
  - Don't Starve Together: the surface's and the caves' saves from a Cluster
    folder.
  - Core Keeper, Vintage Story and Sons of the Forest: put in place of the
    world the server plays, by its newest backup, so it needs a backup first.
    A Sons of the Forest world that was played alone has to be saved as a
    multiplayer game first.
  - V Rising: the last of the world's numbered saves, with a number after all
    of the server's own, since the server plays the last. It needs a backup
    first, and a world saved by the same version of the game.
  - Project Zomboid: the world's folder, under the name of the server's own
    world, by its newest backup, so it needs a backup first. The server keeps
    its settings, mods and accounts; the world's own rules come along.
  - Satisfactory takes a save in the game itself, and the page says how. Not
    yet: TShock.
- Worlds show on the server page, not in Files.
- The games people play most, by the code; none of it has been tried on a real
  server yet. "Told" is whether players hear in the game of a planned restart,
  of downtime and of a stop.

  | Game | Bring a world | What to choose | Told in the game |
  |---|---|---|---|
  | Minecraft (Java) | folder, files, zip, `.tar.gz` | the folder with `level.dat` | yes |
  | Minecraft Bedrock | the same, `.mcworld` | the folder with `level.dat` and `db` | yes |
  | Rust | the same; the same map size and seed | the server's folder | yes, on a server made with the image after 0.49: it takes commands only over its web console |
  | Palworld | the same; a backup first | the folder with `Level.sav` | yes, with `_` for each space: the game cuts a message at a space |
  | Project Zomboid | the same; a backup first | the folder with `map_meta.bin` | yes |
  | Valheim | the same; the same world name | the world's folder, or `.db` and `.fwl` | cannot be: its server takes no commands |
  | ARK: Survival Ascended | the same; the same map | `SavedArks` | of a planned stop; of a box's own stop only where it says who is on |
  | 7 Days to Die | the same; the same map, a backup first | the folder with `main.ttw` | yes |
  | Terraria | the same | the `.wld` file | yes |
  | Factorio | the save's `.zip` | the save | yes |
  | Satisfactory | in the game's Server Manager | the save | cannot be: its server takes no commands |

  Everywhere the world the server has is kept as a backup first, except by
  Satisfactory's own upload, before which the page says to back up.
- A server's VM can be rebuilt at any time: its world comes from storage. It
  moves to another box as below.

## Moving a server

Decided 2026-12-29 (David). The owner moves a server to a box with room, from
its Settings. A world is never written on two boxes and never on none:

1. One home: the controller keeps one home box for each server, and signs
   orders to start it for that box alone.
2. Stopped first: a move begins only once the home has confirmed that the
   server is off and its world taken out. An order that was only sent does not
   count.
3. Locked: until the move ends the controller refuses to start, resize or
   delete it, and the home refuses to start it, also after a restart of the
   box. Only keeping it where it was works.
4. Copied out: the owner's app puts the world as that stop left it into the
   owner's storage and checks its size and SHA-256. A world over 2 GB can't be
   taken out whole, so the server stays.
5. Prepared: the new box holds room and installs the game, under an address of
   its own that only the owner reaches. Nobody can join, the game is not
   started and no backups are made. The home is still the old box.
6. Put in place: the new box takes the world, checks the same SHA-256, lays it
   out and reads every file of it back from the disk.
7. Switched: only once the new box has confirmed that does the controller
   change the home and the server's address, in one step.
8. The old copy: the old box moves its disks to its Trash and can't start
   them, also when it was away meanwhile. They stay until the server has
   started on the new box, for 30 days, and until a backup made there is in
   the owner's storage.
9. Cut off: before the switch, whatever stops or goes away leaves the server
   at home, stopped and whole. The app goes on from what the boxes have when
   it runs again, or the owner keeps the server where it was.
10. A home that can't be reached: no move, since nobody can know whether the
    server still runs there. Its page offers a new server, with a name of its
    own, from the last backup in storage, and says of when that is and what is
    missing: what was played after it, passwords this device has not seen, and
    who was invited.

- The server is off for the whole move, and the app must run for steps 4 to 6.
- With the world go the server's settings with their passwords, its mods and
  its settings files. The RCON password is made anew.
- Both boxes must say that they can (`games-move` among their release's
  capabilities); the controller names the box with room, as for a new server.

## Where they run, and the allowance

Decided 2026-12-08 (David).

- The placement choice is the same as a remote computer's: Any box (the
  member's own first, else any with room), or My hardware only, which has the
  half rule (compute.md, Where things run).
- What a member may run is the whole of every box they added, wherever it
  runs, and never less than 2 cores and 4 GB (compute.md, Allowance): with
  as much hardware as a game needs, it runs on any box with nobody chipping
  in. The line under the choice says what the one chosen means.
- Auto-stop when empty (decided 2026-12-19, David): a server with no
  players for a while backs up its world and stops; it is then asleep. Each
  game has a default in the catalogue (on or off, and the delay), and each
  server can turn it on or off and set its own delay. A stopped server uses
  storage only.
- Wake on first packet (decided 2026-12-19, David): the private network
  answers for an asleep server's address, and the first packet a player's
  game sends to it starts the server. That first try may time out while
  the server boots; the next one connects. Join in the app stays: it
  reaches the address, which wakes the server, and shows it starting.
- One running server per member on other people's boxes, to start; more on
  their own hardware. The number is a fleet setting.
- Players are counted from the game's own query or RCON where the game has
  one, else from connections on the network. Built: the game's own list (16
  games), else the query Steam games answer, asked on the VM's loopback
  (`query.rs`); its "nobody" counts towards auto-stop only once it has counted
  somebody since the game came up, as some games answer it and always say
  none. Where neither tells, the page says so and the server stays up.
  Counting connections is not built.

## Chip in

Decided 2026-12-08 (David). The same applies to sites (compute.md,
Allowance).

- Anyone with access to a server who is a member can give it part of their
  own allowance: cores, memory, or metered time. A server with enough given
  can run a heavier game on other people's boxes.
- They can take it back at any time. If the server then falls short, it
  warns everyone on it, then backs up its world and stops. The box does
  the warning before a stop the controller orders with players on: it
  says so in the game and stops 30 seconds later, holding up no other
  order meanwhile, and at once if another order comes for that server (a
  game with no way to list its players or say a thing stops at once). A
  person's Stop on the page stops the game first, with no wait.
- The owner sees who chipped in and how much; others see only the total.
- Guests cannot chip in.

## The Games screen

Decided 2026-12-08 (David): he really liked how the old one looked, and how
fast it ran. The look is kept, in the app (a Games tile on Home), and it
stays instant.

- The library: a grid of covers with the game's name under each, a search
  that filters as you type, and a Wine tag where it applies. No game is a
  bare colour.
- Steam's covers: the game's own store id's 600x900 library art from
  `cdn.cloudflare.steamstatic.com`, fetched by the app itself, never the
  page (the page's CSP names no outside host), and kept on the device within
  Keep recently viewed (Settings, 200 MB unless changed), the budget Photos,
  Movies, the map and Git share, least recently used first. While Home is up
  and Games is on, all of them are asked for ahead, 6 to 9 MB the first
  time, so Games opens with its covers there.
- They are not shipped with the app: the art is the publishers', and the
  Steam Subscriber Agreement (2.G) forbids distributing Steam's content
  without Valve's written consent. For the games Steam has no cover for
  the app ships our own drawings (`screens/games/art/`), of no game's logo,
  character or texture.
- A box that does not answer is said once, above the server page's tabs,
  with why and Try again; the worlds kept in storage, the invites and what
  the box last said of settings, mods and backups stay (test:
  `what_a_silent_box_said_stays_and_try_again_asks_at_once`).
- A controller up to 0.48 names a rule and no numbers: the app then says
  what the game needs and the most one box offers the member now, from the
  same controller's list. It cannot know a box's true size or what runs
  there, so it advises nothing the list does not show would help.
- A server that cannot start is refused in numbers, by the controller: what
  it needs, the most free on one of the member's boxes and on one of other
  people's (or what is left of the half rule or of their allowance), and
  what they can do now: stop something on the box named, choose Any box, or
  add a larger one. The ribbon keeps the words by its button.
- Opening a game opens the ribbon over the library (David, 2026-12-25: the
  old look, not a card): a 460 px ribbon the full width of the window, the
  450 px rounded cover standing proud of it on the left, the name, a
  description capped at three lines, the settings scrolling inside the
  ribbon with a fade that is gone at the end, and Start at the far right.
  Behind it is the library where it was scrolled, blurred and still
  recognisable, and it is there again on closing. Escape or the veil closes
  it. The blur is on each thing on screen: WebKitGTK without compositing
  draws nothing for a filter over the whole library.
- My servers: a row above the library, each server's cover, name and state
  (running, starting, stopped, failed), and the servers one is invited to.
- A server's page: its address and how to join, state and Start/Stop, then
  sections: Settings, Players (and inviting guests), Chip in, Worlds, Mods,
  Console, Logs. Settings ends with the server's auto-stop (on or off, and
  after how long empty) and how often its world is backed up, the game's
  defaults marked. Worlds has Back up now and the backups.
- Instant: the catalogue is bundled in the app and covers draw over tiles
  already there, the servers list is drawn from the device's last copy and
  refreshed behind it, and nothing on the screen waits on the network. Failing targets in the app's
  walk: the library's first paint under 100 ms, a search keystroke filtering
  the grid within one frame (16 ms), a game's ribbon open under 50 ms, a
  server's page from My servers under 100 ms.

## Mods

Decided 2026-12-08 (David).

- A Mods section on the server page, with built-in browsing of Modrinth
  (Minecraft) and Thunderstore (Valheim, Lethal Company, Risk of Rain 2 and
  other Unity games): mods and modpacks, showing only the versions that
  match the server's game version and loader.
- Anything else by dragging a file onto the Mods section, or pasting a link.
- Mods go into the game's mod folder (per game in the catalogue: Minecraft's
  `mods/` or `plugins/`, BepInEx's `BepInEx/plugins/`), each with an on/off
  switch and remove. A change asks to restart the server.
- Under the hood, mods are kept in storage with history, so a set of mods
  can be rolled back like a world. Never through Files.
- The app tells players which mods to install on their side: the list with
  links, and a modpack code for the Modrinth app or r2modman where the
  source has one.
- CurseForge later: its API needs a key and has its own terms.
- Modrinth and Thunderstore need no key; the app asks them directly, with
  an identifying User-Agent as their terms ask.
- Satisfactory's mods come from ficsit.app (David, 2026-12-26: "we need mod
  support for all games"). Its API needs no key; its terms (read 2026-12-26)
  allow it to any application that is not closed-source, and forbid
  downloading far more than is usual: a file is fetched once for each time a
  person adds it, and nothing is mirrored. Only versions with a LinuxServer
  file for the build of the game the server runs are offered, and SML, the
  loader, comes along as the dependency it is.
- Hangar, PaperMC's own site for Paper's plugins, has a public API that asks
  for no key and gives each file's sha256. Reading it is written
  (`core/games/mods/src/hangar.rs`, on answers in the shape its public code
  gives) and nothing calls it: it is joined to the Mods tab once somebody has
  tried it on the site itself. uMod (Rust) has no documented API: its staff
  call the addresses people use unofficial and about to go, and none gives a
  sum, so its plugins stay ones a person adds as a file.
- Vintage Story's mods come from the game's own site, mods.vintagestory.at,
  by the API the game itself asks: no account and no key. A search leaves out
  what runs on players' computers only; Add takes the newest release for the
  server's game version (or the same 1.20, say), with the mods its own
  `modinfo.json` says it requires. The site gives no hash of a file. Written
  from the site's public code and not yet tried on the site itself. A newer
  version is not announced: Add puts it in the old one's place. Next, once
  their answers can be read: uMod (Rust, which needs Oxide on the server) and
  Hangar (Paper).
- Minecraft Bedrock's add-ons come as files (`.mcaddon`, `.mcpack`, a zip or
  a folder). One file is one row, however many packs it holds; each pack lies
  under its own id in `behavior_packs/` or `resource_packs/`, and the server's
  start names the ones that are on in the world's two lists, leaving what the
  world names itself. A newer file takes the place of the packs it brings
  again; one a person laid in the server's folder by hand is asked about
  first, and one of the game's own is never replaced. If the list of add-ons
  can't be read, backups go on without them and the console says so. Players are sent what they need. Not taken: Marketplace add-ons,
  which are encrypted; add-ons that need experiments, which are a switch in
  the world itself.

## Running a server

Decided 2026-12-08 (David).

- A live console: the game's output as it comes, as a terminal (black, mono, newest
  at the bottom, selectable, Copy all, Up and Down for what was typed, and
  what it waits for when there is nothing), its last line the one to type
  commands into the game. Owner and those with Manage only (an
  organisation's Manage included).
- A server that was started and whose system never answers (box part from
  0.50): its box says for how long nothing was heard and gives what the
  system printed as its console. The app calls it starting for the first
  three minutes, then says that it did not come up and for how long, with
  its console and Try again (a restart); it says running as soon as its
  system answers, however late. Nothing is asked of its game meanwhile, and
  there is nothing to save: no game runs before the box gives its settings.
  With an older box the app counts from when the box first said that the
  system does not answer.
- RCON is spoken by the runner inside the VM, to the game on its own
  loopback, with a password made at creation. The RCON port is never on the
  network. Where a game has no RCON, its console takes the same commands.
- Players: who is on now (query or RCON), with kick and ban where the game
  supports them.
  A ban asks first, by the player's name. Where a game has no kick the page
  says that taking someone off under Who can join keeps them out.
- Two layers of access: the Commonty invite list decides who reaches the
  server at all; the game's own whitelist, optional, is kept in step with
  it where the game has one (Minecraft's `whitelist.json`, Valheim's
  `permittedlist.txt`), so a revoke also drops the player in-game.
- Optional scheduled restarts (daily at a time the owner picks), with a
  warning in the game's chat before.
- Periodic world backups and Back up now (Worlds), the interval set per
  server.
- Auto-stop on or off and its delay, per server (Where they run).
- Logs: the game's output kept for the owner, encrypted in storage, as
  long as the owner sets (compute.md, Logs and monitoring).
- No voice chat.

## What a box sees

- A game server is the authority for its world: the box running it sees
  the world, the players' addresses on the network, and what they type,
  while it runs. Nothing can be end-to-end here, so the page says so, and
  My hardware only keeps a server on the member's own boxes.
- What is stored (worlds, mods, logs) is encrypted in storage like
  everything else.

## Schedule

Decided 2026-12-26 (David): owners schedule downtime and restarts, players are
warned, and Commonty's own planned downtime is warned of the same way.

- The owner or a manager sets it on the server's Schedule tab: restarts (every
  day or on chosen weekdays, at a time), downtime (from, until, a short
  reason) and when players are told (30, 10 and 1 minutes before).
- The server's box keeps the schedule and carries it out, so it needs no device
  of the owner's to be on, and works for servers whose runner is older. A box
  has no table of the world's time zones: the app writes the next five years'
  changes of the owner's clock into the schedule (`plan.js`, `clock`).
- Everyone who may join reads what is next by the server's name in Commonty. In
  the game they are told where it takes a message from its console or RCON.
- Before each stop the world is saved and backed up; if it can't be, the server
  is left running and the Schedule tab says why.
- Off for downtime, a server is asleep to its box: it keeps its room, no player
  wakes it, and it starts again when the downtime ends. Its owner can start it
  before, and then it stays up. One that was off already is not started.
- The tab shows only where the box says it knows of schedules.

### Stops

How each of the 147 games hears a stop. Every one gets a minute to save and
end; one that did not hear its command is then interrupted, given 15 seconds,
and only then ended (80 seconds in all, within the 90 a box gives a VM).

| Hears | Games |
|---|---|
| its start line sends `DoExit` over RCON, and `saveworld` before it for Evolved | 2: ARK: Survival Ascended, Ark: Survival Evolved |
| `quit` over its websocket | 3: Rust, Rust Autowipe, Rust Staging |
| its command over telnet or RCON | 3: 7 Days To Die, Empyrion: Galactic Survival, Palworld |
| its command down its console | 49: Avorion, Banana Shooter, Black Mesa, Brickadia, Counter-Strike 2, Counter-Strike: Source, CryoFall, Custom HLDS Engine Game, Custom ReHLDS Engine Game, Don't Starve Together, Eco, Factorio, Fistful of Frags, Insurgency, IOSoccer, Left 4 Dead, Left 4 Dead 2, Luanti (Minetest), Military Conflict: Vietnam, Mindustry, Minecraft, Minecraft Bedrock, Minecraft: a Modrinth modpack, Minecraft: Fabric, Minecraft: Forge, Minecraft: NeoForge, Minecraft: Paper, Necesse, NeosVR, No More Room in Hell, Open Fortress, OpenTTD, Project Zomboid, Quake Live, Resonite, Rising World Java Legacy, SCP:SL, SCP:SL - Exiled, SuperTuxKart, Sven Co-op, Team Fortress 2 Classic, Terraria, Terraria: tModLoader, Terraria: TShock, Unturned, Veloren, Vintage Story, Wurm Unlimited, Xonotic |
| an interrupt, to the game itself | 53: American Truck Simulator, Among Us (Impostor), Arma Reforger, Astro Colony, Barotrauma, BATTALION: Legacy, Citadel: Forged with Fire, Colony Survival, Conan Exiles Enhanced, Core Keeper, Craftopia, DDNet, Euro Truck Simulator 2, Frozen Flame, Holdfast NaW, HumanitZ, Hurtworld, Insurgency: Sandstorm, Killing Floor 2, Longvinter, Modiverse, Nightingale, Nova-Life: Amboise, Onset, OpenRA: Red Alert, Operation Harsh Doorstop, Pavlov VR, Plains of Pain, Post Scriptum, Puck, QANGA, Rising World Unity, RuneScape: Dragonwilds, Satisfactory, Smalland: Survive the Wilds, Solace Crafting, Soldat, Soulmask, SourceCoop, Starbound, Stationeers, Stationeers (BepInEx), Subnautica, Teeworlds, The Battle for Wesnoth, The Bus, The Front, The Isle, Tower Unite, Valheim, Valheim (BepInEx), Valheim Plus, VEIN |
| an interrupt, which Wine hands on as Ctrl-C | 37: Abiotic Factor, Astroneer, Cubic Odyssey, Dead Matter, Enshrouded, Foundry, Ground Branch, Icarus, Midnight Ghost Hunt, Mordhau, Mount & Blade II: Bannerlord, Myth of Empires, Night Of The Dead, No Love Lost, No One Survived, PixARK, Portal Knights, Risk of Rain 2, Sons Of The Forest, Space Engineers, Space Engineers - Torch, Squad, StarRupture, Stormworks: Build and Rescue, Subsistence, Swords 'n Magic and Stuff, TerraTech Worlds, The Forest, The Lord of the Rings: Return to Moria, The Ship: Murder Party, V Rising, V Rising (BepInEx), Voyagers of Nera, Windrose, Wreckfest, Wreckfest 2, Zombie Survival Game Online |

- The interrupt goes to the game, not to what runs it or reads its output
  (`ending.rs`). The stop is over when the game has gone, not when its start
  line has.
- A server whose runner is older gets a start line that hears the stop itself
  (`start::before`). The box sends it, so it needs the box's
  release and one start, no new image.
- `proton`, `xvfb-run`, `rcon`, `telnet` and `nc`, which start lines call as
  their eggs' own containers have them, come with the line as shell
  functions (`core/games/core/src/start`): 27 games call one.
- A VM that goes off has its runner stop the game first.
- The page: "The game did not stop by itself, so it was ended. What was played
  since its last save may be lost." (Stop, Start it again) where the runner
  says so, and "The game has not confirmed that it saved." where nothing does.
- Tried with stand-in games: each way a start line runs its game, on this
  runner and on the older one's words, and a Windows program under the image's
  Wine and the Steam runtime's wrapper. No game's own server was. That a game
  writes its world when it hears the stop is its maker's part: confirmed here
  for none of them. Games of matches (the Source ones and the like) have no
  world to write.

## Decided 2026-12-19

David decided the questions this page left open:

1. No caps on guest accounts: the names log's 20 live guests and 20 in 30
   days go (Guests).
2. No limit on how many guests one member invites (Guests).
3. Auto-stop is set per game (a default in the catalogue) and per server:
   on or off, and the delay. The game's own autosave stays in its config;
   Commonty's periodic step is a world backup to storage with history, its
   interval set per server (Worlds; Where they run).
4. Joining from inside the game wakes an asleep server: the network answers
   for its address and starts it, the first try may time out while it
   boots, and Join in the app stays (Where they run).
5. Covers are fetched from Steam on demand and cached, in a bounded cache
   like Photos', none bundled; a game's name shows on a coloured tile until
   its cover arrives (The catalogue; The Games screen).
6. An organisation's servers use its grants: Read joins; Manage has the
   settings, console and start and stop (Joining).

## Order of building

1. The catalogue resolver.
2. The runner in the VM image: eggs, SteamCMD, Wine.
3. The settings form, and the Games screen with its timing targets.
4. Console and RCON; worlds in storage; mods.
5. Guests: the account kind, invites, revoking, signing in, and the model.
6. On the remote computers (compute.md): VMs, placement, the network,
   auto-stop per game and per server, wake on first packet, backups at a
   per-server interval, chip in.

## Built and not yet

Built:

- The catalogue (`core/games/catalogue`): `resolve.py` reads Pelican's
  games-steamcmd, games-standalone and minecraft eggs at pinned commits and
  `curated.json`, and writes `core/games/core/src/catalogue.json` (147
  games, 128 with a Steam cover, 40 under Wine) and the app's
  `library.json`; no cover is carried. `curated.json` holds what eggs do
  not say: default ports, memory and cores, world folders, mods, RCON and
  the game's own commands, how to join, auto-stop where a game's differs,
  and the Steam ids of games whose names Steam's search does not find.
- Why it is slow (`app/web/screens/games/slow.js`): a running server's page
  shows its owner and managers the processor, memory and disk it uses of what
  it has, and says what of these is full, or that nothing is. The box measures
  them as it does for Computers (`{"box":{"do":"now"}}`, `now.rs`), without
  waiting for the game. Asked every ten seconds while the page is open. A box
  of before this refuses it, and nothing is shown.
- Minecraft's world settings (`core/games/catalogue/minecraft.py`), for all
  seven Minecraft servers: difficulty, game mode, players, view distance and
  the server's whitelist, first on the form, each a line of server.properties
  written at every start. A server made before them says "as it is now" and
  keeps its own file's line until its owner picks one (`unset` in the box's
  answer). The app leaves out what an older box does not know, so a new server
  there still gets its other settings. They need the box's release; no new
  server image. Not tried on a real server yet.
- The rules (`core/games/core`): the catalogue's checks (paths stay inside
  the server's folder, names are names, commands are one line), the
  settings form and the environment made from it (public default passwords
  replaced, RCON passwords always made), the egg's placeholders (startup
  lines name variables, never values), who may do what at a server (a
  guest joins and nothing more), chipping in and the allowance, auto-stop
  and the backup period with each game's defaults, and the state words.
- Satisfactory's mods (`core/games/mods/src/ficsit.rs`): the newest version of
  each that everything on the server allows (a mod's dependencies, and what
  the mods already there require of them), one that fits left as it is.
  The runner answers `mods` with the game's build, the number
  in `Changelist` of `Engine/Binaries/Linux/FactoryServer-Linux-Shipping.version`
  (JSON, written by Unreal; ficsit.app's own ficsit-cli 0.7.1 reads the same),
  and takes a mod of up to 256 MB in pieces (`mod-write`),
  checks the whole's sha256, unpacks it beside the mod folder with the rules
  every archive has, names it as its `.uplugin` is named and moves it in
  whole, in the place of an older one. A redirect of a download is followed
  only to a source's own hosts. With that file missing or without
  such a number, or a mod whose `GameVersion` asks for another build, the box
  refuses before it touches the server's folder. Tested with the real SML
  3.12.1 and Smart! 35.1.8 from ficsit.app (2026-12-26, the two by-hand tests
  in `core/games/mods` and `core/games/runner`), in a folder laid out like a
  server's; not yet in one that Steam installed.
- The players' pack code (`mod_code` in `app/games/src/games_mods.rs`), for
  Valheim and V Rising with BepInEx: on the Mods tab, for everyone who may
  join. The app gives Thunderstore a profile in r2modman's form (the server's
  name, its Thunderstore mods that are on with their versions, and the newest
  BepInEx pack) and shows the code Thunderstore answers. Thunderstore keeps that
  list for whoever has the code; nothing is given to it before the button is
  pressed. A mod put in as a file is named beside the code. Not for Valheim
  Plus, whose own mod is not on Thunderstore. Written from r2modman's form as
  it was known, tested on stand-in answers: not yet tried with the real
  Thunderstore or a real mod manager. Not built: the same for Modrinth, whose
  app takes a file and no code, which needs each mod's address and hash from
  the box.
- Mods by file (`core/games/catalogue/mods.json`, `core/games/runner/src/mods.rs`,
  `app/games/src/games_mods.rs`): on the Mods tab a person drops or picks a
  file, a zip or a folder. mods.json says for each of the 147 games where mods
  go, what they end in and how they lie (`package`: a folder of its own;
  `files`: loose files, a .pak with its .ucas and .utoc as one mod; `whole`:
  the archive itself), what the person must still set (`say`), or why the
  server takes none (`no`). A game with none of these says that mods can't be
  added here yet. The box unpacks and checks: a mod folder can hold the game's
  own files, so the box keeps which it put in (`.commonty/mods.json`) and
  lists, switches, replaces and removes only those. Where a game loads only
  what its own list names (Conan Exiles' modlist.txt, tModLoader's
  enabled.json, Soldat's mapslist.txt) the box keeps that list, and for Conan
  Exiles the order. Where the names stand among other settings (Wreckfest,
  Onset, Luanti; mods.json, `tell`) they are written before each start, as
  mods by id are. The folders come from each game's documentation; none has
  been tried on a real server yet. Not covered: games that need a line in
  their own config or a loader the catalogue does not install.
- Mods by id (`core/games/mods/src/named.rs`, `core/games/runner/src/ids.rs`):
  17 games whose server fetches its mods itself take a mod's id, or its page's
  address where that has the id, pasted on the Mods tab. The app asks Steam
  for a Workshop item's name, without a key, and refuses one of another game;
  Steam not answering keeps none out. The box keeps the ids
  (`.commonty/mod-ids.json`) and before each start writes them where the game
  reads them (mods.json, `ids`: lines, a key, a JSON list, a variable of the
  startup), beside what the person wrote there; only what it wrote is taken
  out again. A change is used after a restart, when the game fetches it: the
  tab says so. Neither the app nor the box downloads these mods. None has been
  tried with a real game yet. Not built: sources that need an account or key.
- A server keeps the runner it was made with, and its box may be many
  releases newer. The runner refuses a description it can't read, and then
  its server does not start, so `game` in a spec stays in the words of the
  oldest runner in use, and what came later goes beside it (`spec.rs`,
  `Told`). `core/games/core/tests/runner_v0_48.rs` reads today's description
  of every game with 0.48's own code. Where that runner knows no mods for a
  game, the Mods tab says that mods come with a new server.
- Rebuild (`Job::rebuild` in `core/compute/box/src/host.rs`, the box's verb
  in `core/games/box`): the box puts a server on its newest games image, with
  that image's runner. /home stays, so the game, its world, backups, settings
  and mods do. The box does it by itself, for the server's owner only, and
  only while it has a newer image (`renew` in the status); the controller
  takes no rebuild of a game server. The app has the game save and stop first.
  In the app it is hidden (`Source::rebuilds`) until `games-rebuild-vm`, which
  rebuilds a server made by 0.48, has passed: until then the Mods tab says the
  line above. What could go wrong, and what keeps it from doing so:
  - The power goes, or the new system does not come up: the new disk is made
    beside the old one, then the record is written with it, then the old one
    goes, then the server starts. A box that comes back goes by its record.
    `again.rs`: a VM that does not come up then does when asked, and the power
    lost on either side of the record.
  - No room for the image, or a copy that fails: free space is looked at
    before the copy, no piece of it stays, the VM is never turned off and its
    game is started again. The owner is told why (`rebuildFailed`).
  - No new disk can be made, or the record can't be written: the server runs
    again on its old disk.
  - The server's files belong to nobody it knows: the `container` user is
    number 999 in the image (`guest.nix`), as 0.46 to 0.48 gave it.
  - Someone else asks: the box takes the verb from the server's owner alone.
- Mods from their sources (`core/games/mods`, `commonty-games-mods`):
  Modrinth search by loader and game version, the newest matching version's
  primary file and its required dependencies; Thunderstore search by
  community, a package's latest version and its dependencies (the BepInEx
  pack left to the game's egg); every file fetched only over https from
  the sources' own hosts, capped in size, and checked against the sha512
  Modrinth lists. For a modpack's server the loader and game version are
  those of the pack its settings name. Tested on recorded answers.
- Updating a mod from its source: the Mods tab says "1.10.0 is out" beside one
  with a newer version for this server, and Update puts it in, with the newer
  versions of what it requires. The old one goes in the same change that puts
  the new one in, once all of that is on the disk; cut off anywhere, one of
  the two is there (`swap`, test
  `an_update_takes_the_old_ones_place_whole_or_not_at_all`). It stays on or
  off as it was. A backup from before brings no old version back beside the
  new one. Thunderstore's mods are known by their folder's name, ficsit.app's
  by what they say themselves, Modrinth's by the file's sha512, which the
  server tells (`mod-sums`): one made before that has no updates for them, and
  for Thunderstore's the new one goes in and then the old one out. A beta is
  offered only where there is no release. What a mod requires and is there
  already, and no older, stays as it is. Not told: a file from anywhere else.
- The runner in the VM image (`core/games/runner`,
  `commonty-game-runner`; the image `core/games/guest.nix`): the egg's
  install script once (again only with "update on start"), with `apt`,
  `chown` and `sudo` stubbed and SteamCMD inside steam-run; the egg's config
  files rewritten (properties, ini, json, yaml, xml, plain); the startup
  line run as the `container` user in `/home/container`, ready at the egg's
  line or the port bound; three tries, then failed with why; Windows
  servers under Wine with a virtual display; the egg's stop, then a minute,
  then terminate (Stops); whatever the game left running goes with it. The live console (numbered lines, the log turned over at
  8 MiB), commands down the console or over RCON on the VM's loopback,
  players read from the game's list, kick, ban, say and the whitelist with
  checked names, backups after the game's own save command (on the
  server's period, the game's unless the owner set one, and on asking),
  rolling back to a backup, mods put in, switched and removed, auto-stop
  when empty. Every file the runner touches in the
  server's folder goes through a confined directory handle (cap-std): no
  write or read escapes it by `..`, an absolute path or a planted link, and
  archives are checked entry by entry before anything is written. The host
  speaks to it on a socket, one JSON request a line.
- Checks `games-guest` (the image evaluates) and `games-vm` (the runner in
  a NixOS VM installs, configures, runs, backs up and stops a stand-in
  game, on the spec's backup period).
- The guest rules (`core/accounts/guests`, `commonty-accounts-guests`):
  invites by members who manage the thing, accepting with the link's
  secret, revoking by the inviter or a manager, guests refused anything a
  member does, tidying grants whose inviter left, closing unused guest
  accounts; property tests hold the model's theorems on the code.
- No caps on guests (2026-12-19): the names log and the guest rules take
  any number of guests and guest invites from one member; guest sign-ups
  are paced in the users Worker's memory; each open guest invite and each
  grant is kept in a row of its own in the users Worker, read with one
  listing, out of the shared record, and deleted when it goes (a link run
  out, a grant taken off), so a revoke, cancel or leave always applies and
  only an accept waits for room; a unit test pins an organisation's Read to
  joining and its Manage to settings, console and start and stop.
- A box's relay serves a guest's device by its own chain, only while the
  records the box holds have it on some game server's network
  (`relay_gate.rs`, `Guests`); a relay with no records serves no guest, and
  a guest taken off its last server is closed at the next sweep
  (transport.md, Relays).
- The Games screen (`app/web/screens/games`): the library of name tiles
  and covers with search, the ribbon (460 px, the 450 px cover standing proud, the fields
  scrolling with a fade, Start at the far right), My servers, and a
  server's page (address and how to join, Start and Stop, then Players
  with guest invites, Settings, Chip in, Worlds, Mods, Console). The walk
  holds David's targets, failing: the library painted within 100 ms of
  the tap, a search keystroke within a frame, a ribbon within 50 ms, a
  server's page from My servers within 100 ms. Covers are fetched and kept
  by `app/tauri/src/games_covers.rs`, served to the page as `photo:`
  `games/gc/<store id>`; the walk's are made by the app, never fetched.
- The Games screen on real servers (`app/tauri/src/games.rs`): My servers
  are the controller's `games` list and the servers the member is invited
  to are the game networks the device's records put it on, each server's
  state, players, mods and settings its box's word over `commonty/game/1`
  (the status names the game, so a player's app knows it). The list and
  every page are drawn from the last word, kept on the device without the
  server's passwords, and asked again behind the screen: the controller
  paced as the Computers list is, a page's box every few seconds while it
  is open, and the pages of My servers read ahead. Start makes the server
  with the catalogue's cores, memory and disk (the game's twice over and
  room for worlds), then gives its box the form's settings once it is
  placed; the box makes the passwords, which the owner alone sees on
  Settings. Start, Stop, Restart, Delete (to Trash, listed under My
  servers until it is deleted forever), Restore and Delete
  forever for the owner, the game started and stopped for managers (a
  stopped game stays stopped when its VM or box boots again, until it is
  started or the owner stops or restarts the server);
  settings with auto-stop on or off and its delay, the backup interval and
  update on start, a running server restarted to take them; the console;
  kick, ban and say where the game has them; mods searched on Modrinth or
  Thunderstore through `commonty-games-mods`, each with what it requires,
  checked and put in, switched and removed, with a restart offered; chip
  in and take back for invited members (the owner's invite list as the
  records hold it goes with it), the owner seeing each giver. Join sends a
  packet to the server's address over the device's network (the app's own
  stack, or the system's), which wakes an asleep server, and the page shows
  it starting until it says it runs.
- Stop, Restart and Delete ask the game, through its box, to stop its own
  way first ("Saving the world…"), for the minute the box gives a game, or
  20 seconds for a box that says nothing. A box that hangs up, does not
  answer or says anything else than stopped ends nothing: the page says "The
  game has not confirmed that it saved", with "Stop anyway" and "Keep it
  running" (which starts a game that stopped late). "Don't wait" opens that
  question at once, and the game's answer then ends nothing by itself.
- Worlds in storage (`app/tauri/src/games_worlds.rs`): a pass every five
  minutes while the app runs, one at a time and at most eight servers,
  asks each of the owner's servers' boxes for its backups and takes the
  newest, if no device of the owner's has, a piece at a time, into
  storage (Worlds). Back up now asks the game to save and takes it at once.
  The Worlds section lists the kept versions newest first, the box's own
  backups, and the worlds of the owner's deleted servers of the same game;
  any of them rolls the server back (its VM started first if it is off, a
  kept version put on the box, then the runner's roll back), and a kept one
  downloads as its zip. The walk drives all of it on a stand-in source with
  no network (`walk_games.rs`), David's targets held.

- The controller places game servers (`core/control/worker`, games.rs;
  the requests in compute.md, Interfaces for other services): a member's
  device asks `game-create` with the catalogue's figures, and the
  controller picks a box as for a computer, one with the `games` image
  ready. It places the server on its owner's network and on its own game
  network (`NetId::of("game", "game:<owner>:<name>")`), node
  `<name>.<owner>` on both, and orders its box to make and start it.
  `game-change` starts, stops, restarts, resizes (a running one is
  restarted at its new size at once, so it never runs larger than it is
  charged; the disk only grows; until its box answers, it is charged the
  larger of the old and new sizes, and if the box refuses, the old sizes
  come back, the allowance is checked again (a server it no longer covers
  stops), and the refusal stays shown until a resize succeeds; an unknown
  outcome is no refusal, and such a resize, or one whose order ran out, is
  settled at the larger of each size, so no server stays resizing), deletes, restores and purges, and
  `games` lists the member's servers with their address, state, box,
  pending order, failure and chip-ins, and what they chipped in to
  others'. Computers' requests never see a game server, nor Games' a
  computer.
- The allowance on other people's boxes: a running server takes from its
  owner's allowance (all the hardware they added, at least fleet.json's
  `alwaysOn`, less all they run and what they gave away), and what members
  chipped in to it adds to that; a stopped one takes nothing. One running
  server per member there, fleet.json's `gamesElsewhere`, which counts none
  on their own boxes. A running server is not stopped because a box of its
  owner's stops counting. Starting one there again is admitted again. A server the box put to sleep stays running in the
  controller's record, holding its place and room, so a wake needs no
  admission.
- Chip in (`game-chip-in`): a member (never a guest: the names log's
  members only) gives a server cores and memory from their own allowance,
  never past it (`placement::chip_in_allowed`), and takes it back at any
  time. Giving needs the server's invite list as a device of its owner
  signed it, naming the giver; the controller checks the signature, that
  the device is the owner's, and that the list is no older than one it
  has seen with a chip-in. Taking back needs nothing; a running server
  that no longer fits is stopped (its box backs its world up as it
  stops). A giver the names log no longer lets run work (banned,
  removed) loses their chip-ins at the next renewal of the log, or at the
  next game request, and a server then short stops; such a stop, and one
  for a chip-in taken back, is ordered even when the box's orders are
  full, and waits for its box however long it is away (other orders run
  out after a day). Taking back is a giver's alone: anyone else, invited or
  not, is told `no such game server`, as for one that is not there.
  Deleting a server gives every chip-in back. The owner sees each
  giver, the giver what they gave and the total.
- The box takes these orders as they are (`commonty-compute-box`,
  `the_controllers_game_server_orders_are_taken`: the games image, both
  networks, a resize while running).
- Rows written: `ROWS_PER_GAME_CREATE` (6) and `ROWS_PER_CHIP_IN` (4: 3
  measured, and a stop order besides), measured in `controller_rows_written_a_day`.

- A game server is a computer on a box (`core/compute/box` games.rs;
  compute.md, Built and not yet and Interfaces for other services): the
  `games` image, its runner on the game channel, the owner's settings kept
  by the box and made into the runner's spec at each start
  (`commonty_games_core::spec`: the catalogue's game or a custom one, its
  checked settings, passwords made once and kept, update on start, auto-stop
  on or off and its delay, the backup interval, each with the game's
  default). The runner waits for its spec before installing, says `asleep`
  when auto-stop stopped the game, and keeps backups on the VM's /home: the
  last three, the newest of each of the last six hours and the first and
  newest of each of the last seven days with one, a world nobody changed
  once. Room for the next one stays free, and a tenth of the disk where
  letting some go is enough for it: of the two closest in time the older
  goes first, the last of another day after those, never the newest nor the
  first of its day. Where only two fit, the new one takes the newer one's
  place, so that a world broken since does not push out the one that was good
  for longer; once the newer is a day old, or the older a week, the older goes
  instead. The one that stays is read to its end before the other goes, and where a new one does not
  fit beside one, none goes and the page says how much larger the disk must
  be. The box lists them, takes one out and puts one back as a
  zip archive, a piece at a time, and rolls back (the world as it was kept
  first; a backup the disk has no room for, or that does not read to its
  end, is refused before anything here is touched). An asleep server's VM is shut down by the box after its newest
  backup is copied out, and `wake.sock` starts it again. `games-vm` drives
  the runner over a real virtio-serial port, the spec first.
- Wake on join from inside the game (David's decision of 2026-12-19): a
  player's first packet to an asleep server's address, admitted by the
  network, starts it through the box's `wake.sock`; that first try may
  time out while it boots. The app reaches a server with
  `commonty/game/1` (compute.md, Interfaces for other services), held to
  each person's place by the records the box holds: owner and managers
  (the invite list's, or Manage over the owning organisation) everything,
  invited members, the organisation's Read and guests its status, players
  and mods list; its credentials to the owner only.

- Guests in the app (`app/tauri` guests.rs, account.rs; `app/web` signin.js,
  games.js): on a server's page the owner makes a guest link
  (the names log's `invite-guest` and the guestbook's `Invite` for the key
  its secret makes) and takes guests off (the guestbook's `Revoke`, the
  signed ledger offered to the box at once); the link pasted at Join holds a
  username like a member's invite, then a display name and this device are
  the account, no password, recovery key or email, and the link is taken
  for its server (`Accept`, the link key's proof over the account). A guest
  already here pastes another link in Games to add that server. A guest's
  app has Games alone: the servers they reach with their owners and
  addresses, whether each is up, who plays and which mods, Join (a packet
  to the address, which wakes an asleep server), Leave, and joining the
  network through the system, which a member has in Settings. Refusals read in
  plain words: a used or taken-back link, an expired one, a name taken,
  sign-ups too fast. `e2e_guests.rs` runs it against the users Worker's
  logic over HTTP.

Not yet:

- Next: mods that did not change kept once on the server's disk, whatever
  number of backups holds them, and the room counted that way: today every
  backup has a copy of them, so on a small disk mods of a gigabyte leave
  room for two or three.
- A guest's device reaching the fleet, and the link opening the app: designed
  (How a guest's device reaches its server), not built. Today the link is
  pasted, and nothing tells a guest's device where its server or the relays
  are ("My servers").
- The whole guests ledger goes on beside the servers' records for boxes and
  apps of an earlier release, which past about 150 grants take no newer one
  (compute.md, Limits). The users Worker keeps it beside the guests' list
  and holds an accept back (never a revoke, cancel or leave) once that nears
  the storage's 2 MB value.
- Organisations' servers at the controller: joining by Read and settings
  and console by Manage are the box's, from the access records it holds
  (above); the controller makes servers for members only. What it would
  add is a server an organisation owns, started, stopped and resized by a
  device of an account with Manage, checked on the organisation's access
  record sent with the request, and placed on the organisation's own boxes
  or its pool on other people's, which waits on how members contribute to
  that pool (compute.md, Open).
- A server's planned stops do not go along to another box.
- An invite list carried with a chip-in held to the request's size
  (about 200 accounts).
- A custom server from an egg or a
  Dockerfile, mod files by link, the players'
  modpack for Modrinth's games, logs kept in
  storage, and everything else.

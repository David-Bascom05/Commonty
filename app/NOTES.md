# App: notes on what differs from the design, and what is not done

## The device key

- The device's own storage key pair (storage's `keys::DeviceKey`) has its
  secret in the app's key store (TPM, keyring, Android keystore, Mac login
  keychain) under `device-key`, and in memory only while unlocked
  (`tauri/src/devkey.rs`). The storage folder holds no secret: the account
  (signed, public), `inbox-key` (public), sealed inbox items, and the
  catalog and its log sealed at rest. The owner key generations are opened
  from the account with the device key at each unlock and never written
  (`Client::open_with`).
- The catalog (file names, sizes, times) and each log record are sealed
  under a random key kept in `local-key`, itself sealed to the device key,
  so they open only while unlocked. A plain catalog from before is sealed at
  the first unlock. Still readable on disk: the account's device names, and
  which boxes there are (`where`, `bindings.json`).

## Devices from before per-device keys

A device set up earlier has the owner's master key in a file in its storage
folder: `key`, or `recovery-pending` where an earlier build of the app moved
it. Earlier builds also left `device-key` and `ring` there. The app reads the
master key into memory only until the account lists this device: the first
unlock that reaches a box adds the device's own key with a link the recovery
key signs (storage's `refresh_account`). From then on none of those files is
read, and each unlock prints the paths of those still there.

The app never deletes them. Remove them by hand after that unlock (the app
quit), from the storage folder in the app's data folder:

- Linux: `shred -u ~/.local/share/org.commonty.app/commonty/{key,recovery-pending,device-key,ring}`
- Mac: `rm -P ~/Library/Application\ Support/org.commonty.app/commonty/{key,recovery-pending,device-key,ring}`
- Windows: delete `key`, `recovery-pending`, `device-key` and `ring` in
  `%APPDATA%\org.commonty.app\commonty`

Removing `key` or `recovery-pending` before a box was reached leaves the
device unable to open its files; the recovery key still sets it up again.

## The storage folder

It is `commonty` in the app's data folder. Earlier builds used `storage`,
which on Linux is also where WebKitGTK keeps the window's site storage. At
start, storage's own files there are renamed into `commonty` (only storage's
names, never WebKit's; nothing copied or deleted), once, while `commonty`
has no catalog yet.

## Saving while locked

A file saved while locked is sealed to the inbox key of the account's current
generation (a public key derived from it, storage's `inbox.rs`) and kept in
`commonty/inbox/` on the device. The next unlock opens each item and saves it
like any file, in the order saved, and the next sync uploads it. Not done:
uploading while locked, since every request to a box is signed with the
device key. If the account moved to a new generation since the last unlock,
saving waits for an unlock. A crash between taking an item and removing it
takes it again at the next unlock: one more identical version.

## Locking with the computer

Linux: logind's Lock signal, LockedHint and sleep. Windows: a hidden window
registered for the session's notifications (`WM_WTSSESSION_CHANGE`,
`WTS_SESSION_LOCK`) and `WM_POWERBROADCAST` suspend. Mac: the distributed
notification `com.apple.screenIsLocked` and NSWorkspace's will-sleep. Windows
and Mac are compile-checked here; GitHub's runners run them.

## Android

The keystore key needs the person: it works for 30 minutes (the idle lock's
default; `keystore::AUTH_WINDOW_SECS`) after a fingerprint, face or the
phone's PIN (Android 11+: strong biometric or device credential; older: any
unlock). Past that, unlocking shows the phone's confirm screen and asks to
unlock again. Turning the lock screen off ends the key; the phone then joins
again. The key has a new name, so a key made by an earlier build is not used.
The key is made in the phone's StrongBox (its own secure chip) where the
phone has one, else in the keystore's trusted environment; which one is in
the app's log.

The APK (`app/android.nix`): the window's crate built with the Rust
project's own toolchain (nixpkgs' has no Android standard library) and the
NDK, put in an APK by Gradle offline from `app/android` with every Maven
file pinned in `app/android/deps.json`. The Kotlin tauri and wry generate
is made in Nix the way their build scripts make it, and the Rust build
fails if the two differ. Phones get arm64 only; the emulator test builds
x86_64. Released APKs are signed offline (docs/internal/releases.md).
Builds are reproducible but for Tauri's random isolation identifiers.

The phone's own screens are Kotlin (`app/android/.../Phone.kt`), called
from Rust (`tauri/src/android.rs`), never from the window: the code
scanner (zxing, on the phone; the camera is asked for when first used),
the save and open dialogs (Android gives the app a place to write to, or
files to read, never a path), the "new mail" notification, the installer.

Updates: the same signed `app.json` and `update.json` as the other
systems, checked in Rust (Tauri's updater does not run on Android): the
APK must be a file of exactly the listed release and signed with the
update key for that version (`commonty_app_core::update`). It is kept in
the app's cache and handed to the system's installer, which asks the
person to confirm when the app is next in front (the first time, Android
asks them to let Commonty install its own updates). Android also refuses
an APK signed with another APK key or older than the installed one.

Locking: the phone locking (or its screen going off) locks the app at
once. Off the screen, with the phone unlocked, the app stays unlocked for
the idle window (the idle setting, as on computers) and never more than 30
minutes (`lock::OFF_SCREEN_MOST`), then locks. While unlocked a foreground
service (`UnlockedService.kt`, "Commonty is unlocked") keeps the app
running, so syncs go on, and mail taken in after a sync is said as "N new
messages" when the app is not in front; with the phone locked nothing is
unlocked to sync, so mail that came meanwhile is said after the next
unlock's sync. Notifications are asked for at the first unlock. Off the
screen only the person counts as activity: the page's own timers do not
keep the app unlocked. When the phone cannot say whether it is locked or
the app is in front, the answer is "locked" and "not in front". While
unlocked the window is kept out of recents' snapshots and screenshots
(FLAG_SECURE). The "unlocked" notice is not shown on the lock screen.
Dialogs over the app (scanner, passkeys, save) do not lock it.

New mail while locked: `Push.kt` asks the phone's UnifiedPush distributor
for an address when the app is unlocked and leaves it with the mail service
signed by the device key (`push.json` keeps what was left, so it is sent
again only when it changes); the service wakes it with four encrypted bytes
and `PushServiceImpl` shows "New mail", without Rust or any key. VAPID: the
service's key, public half in fleet.json `mailPushVapid`. No distributor
installed, or one never opened (Android sends a newly installed app no
broadcasts until it is first started): no wakes. Tested on the test phone
2026-12-05 with ntfy from Google Play and ntfy.sh: the mail Worker's code
woke the phone asleep at its lock screen, the app not running, and it
showed "New mail" within two seconds.

Asking again (`ask_again`: revoke, adding a security key or passkey, the
password): on Android the phone's own prompt first (`Presence.kt`:
BiometricPrompt with strong biometrics or the device credential, bound to
the AES key `commonty-presence` that needs the person for every use,
StrongBox where there is one); then the device key as before.

Passkeys: id.commonty.org's `/.well-known/assetlinks.json` names the release
APK key (`workers/assetlinks`, a Worker on that one path, and on
commonty.org's while keys made before the move are signed in with). Builds
signed with other keys cannot use passkeys there.
Adding one asks for the PRF output when the passkey is made; when a provider
gives none then, the app asks for the new passkey on the phone only
(`getNow`) a few times over about 7 seconds, since the manager lists it a
moment after it says it made it (Google Password Manager on the test phone,
2026-12-05), then once more as usual.

Git: no git binary on a phone. The mirror takes packs in, checks objects
and sets refs with gitoxide (`core/git/remote/src/gixops.rs`, tested
against git), and Git only reads: the page hides New, Settings and
branches' changes, and the app refuses every action that writes.

The emulator test's and the test phone's build (`android-vm`,
`android-phone-apk`) is debuggable under the same package name: adb can read
everything the app holds there, so it is for test phones only, never one
with a real account. In it, files named `walk`, `keystore-test` or
`scan-test` put in the app's folder with `adb shell run-as` start the walk,
keep and read back a secret with the keystore (logging StrongBox or not),
or open the code scanner; each is taken away as it is seen.

Not backed up by Android (`no_backup.xml`): the app's files open only with
this phone's keystore key.

## The device PIN

The TPM store wants the device PIN, typed into the page. The page reads it
from the field straight into the one `unlock` call and empties the field
before awaiting it; no page variable keeps it (checked by
`core/tests/config.rs`). Rust takes it as `Zeroizing<String>`. What remains:
the field holds it while it is typed; the JavaScript string lives until the
page's garbage collector takes it, and cannot be wiped; Tauri's IPC buffers
(the isolation frame's sealed payload, opened and parsed in Rust) are freed,
not wiped. A native prompt would avoid the page but not the toolkit's own
buffers; it is not built.

A new PIN is exactly 6 digits: the page's field takes digits only, 6 at
most, and its form does not submit short (`kit/pin.js`); the app refuses
anything else when it makes the device key (`devkey::check_new_pin`). An
existing key opens with the PIN it was made with, whatever its length.

Settings, This device, Device PIN (stores that want one): `change_pin`
takes the current PIN and a new 6-digit one, both through `take()`. The
device key is opened with the current PIN, checked to be the key this
device holds, kept again under the new PIN and read back with it; if that
fails it is kept under the old PIN as before (`devkey::change_pin`). The
device key is the only thing the PIN protects, and the key itself does not
change, so nothing else is sealed again.

## Connections to boxes

Boxes in the catalog named by network address (`net:<key>?direct=...&relay=...`,
added by a device with the storage command) are reached with core/storage/net's
`RemoteStore`: straight over Noise on a shared network, through the relay
otherwise, every request signed by the device key, nearest first by measured
round trips (`tauri/src/net.rs`). The relay's Worker is given the account once
per run. Where boxes are is taken from the Worker only when the device knows
the Worker's key, and checked by the client. Each unlock connects, takes in
the inbox, syncs (other devices' files appear) and connects again. The window's
commands are unchanged. A device the boxes' account no longer lists (revoked)
does not unlock, and locks at the next sync.

While unlocked it syncs every 5 minutes, and at once when the network
changes (the local addresses its routes would use; nothing is sent to learn
them). Before each sync every box is tried side by side. One that does not
answer is left alone for 30 s, doubling to 5 minutes, and every call to it
fails at once meanwhile, so away boxes cost one connect timeout (3 s) per
sync together, not one per box and call; a new network tries them all again
(`core::sync`, `net::Reach`). The window's commands wait while a sync runs.
Not done: showing a box that is away.

## Offline

While unlocked the app asks the users Worker, the storage Worker (the
relay's, else fleet.json's `storageUrl`) and the mail Worker whether they
answer: any HTTP answer within 5 seconds counts, every 5 minutes, every 30
seconds while one does not (`tauri/src/online.rs`). A change is put on the
window as the event `commonty-reach` (`{ offline }`), with `window.eval`, so
the page needs no permission to listen; `status` carries `offline` too. The
page shows the banner on every screen of the app while one does not answer.
"Try now" (`try_now`) asks at once and, once they answer, syncs.

## Signing in

- The window's `sign_in` takes the steps (hold, create, join, poll, recovery key, security key, passkey, password) and returns
  what to show (`commands::Step`); `manage` approves a new device, revokes a
  device or way, adds a security key or passkey, sets the password. Revokes
  and changes to the ways in ask again (`KeyStore::presence`, then
  `HeldKey::load`): on Linux the TPM store opens the key with the PIN again;
  on Windows a key Windows Hello keeps in the TPM signs a fresh challenge,
  which needs the person's Hello PIN, face or finger every time (no Hello
  set up: refused, saying how to set one up); on Mac LocalAuthentication
  asks for Touch ID or the Mac's password every time (unanswered in two
  minutes: refused). Android's keystore asks for the person once every 30
  minutes, not every time; Linux's keyring store (no TPM) has no check of
  its own. GitHub's runners show only the refusals: no Hello on Windows,
  and no one to answer on Mac; the gesture itself is untested there. There is no owner setup: the first person joins with the
  first invite's code (`commonty account first-invite`) like anyone.
- The page reads every secret field (PINs, the password, the recovery key)
  through `take()`, which empties it as it reads, straight into the call
  (checked by `core/tests/config.rs`, over every script of the page). The
  recovery key is the one secret sent to the window, once, to be written
  down; nothing is typed back.
- `admin` (admins only, checked against the users log): the members as the
  log lists them (the removed left out), an invite by email (the users
  service mails the code), the open invites with their addresses (the users
  service's `/v1/invites`, for admins only) and cancelling one, making an
  admin (proposed; the owner's proposal is approved at once), making an admin
  a member again, and removing a member; never the owner, and the page shows
  no action on the owner's row or one's own. Cancel and Remove confirm in the
  row. A removed member's devices do not unlock ("removed from the fleet").
- The users service's address and the fleet's key are fleet.json's
  `usersUrl` and `usersOwner`, built in; a build without `usersOwner` cannot
  sign in. The account this device belongs to is `account.json` in the app's
  data folder (public: the username and the account key).
- A new device asks through the users Worker's mailbox, not a box: its join
  request, its co-signature as a way in, and the approval with the boxes
  sealed to it (storage's `request_join_in`, `approve_in`, `finish_join_in`).
  A device waiting for approval asks every 3 seconds; with a key store that
  wants the PIN it asks when the person presses again with the PIN.
- A security key, a passkey and a password are key pairs made from what
  they give back (`commonty-accounts::ways`); each is a member of the storage
  account (never synced, so cleanup never waits for it) and a way at the
  users service. Signing in with one on a new device adds the device with a
  link that way signs (storage's `join_with_way`). The boxes come from the
  storage Worker, else none (tests give them).
- Each unlock checks the device is still a way of the account at the users
  service (a revoke there locks it) and records a sign-in at most once a day.

## The inbox

- `mail` lists (taking in what the boxes keep first), opens, marks, labels,
  sends member mail and makes and switches aliases. The window gets only
  what it shows: summaries, the message's text, Reply's tooltip.
- Taken in: each `mail/<id>.<length>` in this account's space on each box,
  opened with the generation it names; the message kept as `mail/<id>.eml`
  and its entry in `mail/index.json` (the account's own sealed files,
  synced); then the box's copy deleted. Those files are left out of the home
  screen's list. The list's first words are in `mail/words.json` (`words.rs`),
  apart from the list because an older app would drop them from it.
- Spam: `mail/filter.json`, naive Bayes trained only by the member's marks
  (`core/src/spam.rs`); filtered mail is marked spam with the label
  `filtered`, which a mark of the member's replaces. Member mail is never
  filtered. Two devices' training is merged by keeping the larger counts.
- Search: the summaries, then each message's text, on the device.
- Member mail: the recipient's account from this device's own checked users
  log, and its mail key as one of its devices signed it (checked against
  that log; never older than one seen before, kept in
  `mail-keys-seen.json`, and the keys themselves in `mail-keys-whole.json`,
  on this device only); the mail Worker's `lookup` only routes, and a send
  stops if it routes a username elsewhere or holds another key. To an alias,
  whose owner only the mail service knows, the person confirms the username
  it reaches before anything is sealed. Sealed here (`seal_for_member`),
  handed to `/mail/deliver`. Cost: the
  sender cannot see the recipient's storage chain, so the generation is the
  one the recipient's device signed, not checked against their boxes.
- Sent mail: after the mail service takes it, the same message is sealed
  to this account's own mail key (current generation), signed by this
  device, with `sent_to` in its summary, and taken in at once like any
  message (`keep`): kept as the account's own file, in the index as sent,
  synced to its other devices. `sent_to` is believed only on mail that
  opens as from this very account. A copy not kept is reported beside
  "sent", never as a failure to send.
- Reading (`core/src/message.rs`): mail-parser for the parts, headers and
  charsets; ammonia for HTML, a short list of tags and attributes, no
  styles, every image source dropped unless it is a `cid:` part of the
  message that is really a PNG, JPEG, GIF or WebP (handed over as a data
  URI; the content policy gained `img-src 'self' data:` for it, nothing
  remote). Link targets are replaced in the frame by placeholders with the
  real target as the title. A click there goes nowhere: WebKit does not
  navigate the frame (the frame test's own finding), so neither the page
  nor the app can tell which link was clicked without loosening the frame,
  and HTML mail's links do not open now (the links list under the message
  went with the new design). Text mail comes to the page already split at
  its links (`message::text_parts`): the page draws a link only from the
  app's own list and finds none itself, asks "Open <host>?" with that
  link's host, then `openLink` by index, so the app opens only a link the
  message holds, and only http or https. HTML with more than 20,000 tags,
  more than 1,000 MIME parts or a cleaned document over 4 MB is shown as text: the HTML parser's work
  grows with the square of the nesting.
- The page's one frame (`mail-html`) is `sandbox="allow-scripts"` (never
  same origin, forms, popups or navigation), and its document comes only
  through `srcdoc`, with its own content policy inside that allows one
  script by hash: the app's `message::FRAME_SCRIPT`, written into the
  frame's head. On a click on a link it keeps the frame where it is and
  posts `{link: n}` to the page; the window's policy names the same hash,
  as a srcdoc frame inherits it. The page takes the message only when its
  source is the frame's window and `n` is an integer among the message's
  links, then asks "Open <host>?" and `openLink` by index: the app parses
  the message again (`message::link`) and never uses an address from the
  frame. Script-free links (a `commonty-link:` navigation or an address the
  app serves) never reached the app: the window's `default-src 'self'`
  stops the frame's navigation before any hook sees it.
  `audit::audit_page` (run by `--audit` and `core/tests/config.rs`) fails
  on a looser frame, another frame, or page code that makes frames,
  touches the sandbox, posts to or reaches into the frame, or writes
  markup. Not yet checked on Windows: Tauri says WebView2 adds its
  start-up scripts to every frame, so they may run in this one too; the
  message's own code still cannot run there to call them.
- The frame in the real engine: `--frame-test` (`tauri/src/frametest.rs`,
  run by the app check under Xvfb with WebKitGTK, Mesa in software) opens
  a hostile message in the mail screen on the walk's made-up account, then
  puts hostile HTML in the page's frame raw, raw inside the app's frame
  document (its policy and click script, no cleaning), and as the inbox
  cleaned it, every remote load, script and link pointed at loopback
  listeners, and clicks the links with xdotool (a control click beside the
  frame proves the clicks are real). No message's script runs or posts to
  the page, the page never moves, nothing asks for anything. Each cleaned
  link's click reaches the page as its place only, asks "Open <host>?",
  and openLink opens exactly that link of the app's parse (the browser
  left out). Messages from the page itself, and places out of range or not
  whole numbers sent from the frame by the app's own script, ask nothing
  and open nothing. One finding, on the raw document only: clicking a
  `target="_blank"` link makes WebKit open a TCP connection to the target
  (nothing sent) before the sandbox refuses the window. A sender could see
  that click; the inbox never gives the frame a link target (placeholders
  only), and the cleaned document caused no connection.
- Files to attach and where to save an attachment are picked in the
  system's dialog (tauri-plugin-dialog, called from Rust; no capability
  grants the window it); the picked files are held in memory as the draft
  until sent or the app locks. Links open through tauri-plugin-opener, the
  same way. On Android the save dialog gives a content address, not a
  path: saving there is not built.
- A message taken in is kept as `mail/<id>.<hash>.eml`; an id already in the
  index is dropped unread from the box, so nothing replaces a message taken in.
- The account's mail key is published to the users Worker at each unlock and
  after a revoke (the generation moved); the names table carries it.
- fleet.json's `mailUrl` and `mailWorkerKey` are built in; without them the
  inbox says the mail service is unknown.

## Hardware

Settings, Hardware: the member's own boxes and the account's storage
(docs/design/accounts.md, Privacy and Storage limits; `tauri/src/boxes.rs`).
The window's commands, none of which carries a key:

- `my_boxes()` → `[{ id, name, added, up }]`: the boxes on this account,
  oldest first. `id` is the box's name in the fleet (`box-7f3a`), what the
  other two take; `name` the member's own (1 to 64 bytes of printable text);
  `added` seconds since 1970; `up` whether the box answered this device when
  last tried (each sync tries every box). No per-box storage.
- `rename_box({ id, name })` → `{ id, name, added, up }`.
- `remove_box({ id })` → nothing. Off the list at once, and nothing new of
  the member's goes there; the member's pieces on it move to other boxes at
  this and later syncs (storage.md, Removing a box). A box away, or no
  room elsewhere, leaves them there until it can; nothing is lost meanwhile.
- `storage_usage()` → `{ used, limit }` in bytes, for one "X of Y" bar:
  every piece stored, spares included, against the larger of what the
  account was granted (nothing is granted yet) and what its boxes give
  (their sizes as they say them, for the boxes this device reaches).

- `add_box({ id })` → `{ id, name, added, up }`: the box onto this
  account by the name its screen shows, named the same until renamed
  (storage's `mine::add_box`, as `commonty-storage mine add`).

Each answers an error string when locked or when the storage Worker is not
known (no box reached through the relay).

The control Worker (`tauri/src/control.rs`, one command `control({ action })`,
every request signed by this device or by the key it made for one box, every
answer checked against fleet.json's `controlKey`):

- `claim { code }`: the box showing that code on its console joins the fleet
  as this account's. The Worker gives the box's key and the admins' published
  keys; the app checks those against the names log itself, signs the
  ownership record, seals it to exactly those keys, and makes a key for the
  box, kept with the account's others (`box_keys.rs`,
  docs/design/box-keys.md): every device of the account has it.
  Refused while no admin has published a key.
- `joined`: the account's boxes, whichever device added them, each with its lifecycle, when it
  last reported and its release (`box-status`, asked with the box's own key).
- `change { key, change }`: pause, resume or retire one of them. A retired one
  leaves the list on every device.
- Admins: `publishKey` has the account's key for box records published, at
  once or, when only this device has it yet, after the sync that takes it to a
  box; after a removal a new one is published by itself; `adminBoxes` lists the fleet's joined boxes, whose each is read from the
  record sealed to this admin and judged against the names log, and re-seals
  records to the current admins on the way, only to keys the names log backs
  and only when the Worker's list is exactly those; `removeBox { key }` takes
  one out for good.

Settings shows them: Add a box asks first for the code on the box's screen,
then for its storage name; Hardware lists the boxes in the fleet with Pause,
Resume and Retire; Admin has "Box records" (Publish) and "Boxes in the fleet"
(whose, and Remove). Bans with the 30-day download window are the members
list's "Ban uploads" and "Extend 30 days".
The tab shows the storage bar, then the boxes with Rename (in place) and
Remove (confirmed in the row); a box that did not answer is marked Away.
Add a box opens its own page: get an install stick (the admin makes it; no
command is shown), start the box from it, type the name on its screen, then
wait until this device reaches the box. The page cannot offer the boxes
that joined the fleet and are no one's: the "this box is mine" records are
sealed, and what anyone but an owner sees is the same whichever account owns
which box (accounts.md, What is proved, item 6), so no one can list unowned
boxes without learning which are owned. The box is named, not picked; a
wrong name is a box this device never reaches, and is removed like any.

## The page

Plain HTML, CSS and JavaScript modules, no build step: `index.html` (the
shell and the one mail frame), `app.js` (screens and calls), `kit/` (the
palette as CSS variables and one custom element per component),
`screens/`, and `fonts/` (Public Sans and IBM Plex Mono, OFL). `--walk`
(`tauri/src/walk.rs`, run by the app check under Xvfb) clicks through the
main screens at desktop and phone size with the commands answered from a
made-up account, and fails on any page error, console error or warning,
or content policy refusal.

`--walk` and `--frame-test` keep to themselves however they are started
(`tauri/src/headless.rs`): before GTK starts they refuse unless `DISPLAY`
is a local display an Xvfb process serves, drop `WAYLAND_DISPLAY` and set
`GDK_BACKEND=x11`, and move `HOME` and the XDG data, cache, config and state
folders (so the app's data folder and WebKit's storage and cache) to a fresh
temporary folder. The walk check holds them to it: refused with no display
and on a display no Xvfb serves, and the folders it was started with are
still empty after the walk.

## Git

The window's `git` command is answered by `commonty_git::app`: the member's
repositories are mirrored from storage into bare git repositories in the
app's data folder (`git/`), in the clear on the device as any clone is, and
read there; mirroring runs git, so git must be installed. Each action is
checked at the window's edge first (`core/src/git.rs`). Other members'
public repositories are read from the site by the app (`do: "public"`, only
the site's own GETs), never by the window.

## Organisations and spaces

The window's `org` command (`core/src/org.rs` checks every action at the
window's edge; `tauri/src/org.rs` answers it). Records come from the users
Worker through `Users::access_read`, checked whole against the names log;
the newest of each seen is kept in `access-seen.json` (twice, trust.rs), so a Worker cannot
show an older or another history after a restart. What the window shows and
what the person may change is worked out on the device from the checked
record: every change is tried on a copy with `access::act` before it is
signed and sent; when another change took its place first (the Worker
answers "Index") it is read and sent again, up to four times more. Usernames
are found in the checked names log. Every change to who reaches what asks
again (the key store's own check, as `manage` does for revokes), checked in
Rust whatever the window sends: a role, a grant, a team and its people,
handing over ownership, and every take-back; only the settings, leaving and
founding do not. A role is never given to someone not in the organisation
(add them instead). Each organisation's record is the one this device first
saw for it (`access-orgs.json`): another record the Worker lists for it
later is refused and shown as an error, never read in its place.
Someone with grants only is sent their own grants and nothing of anyone
else.

Settings, Organisations: families, then the other organisations, each with
its own New; an organisation's page has People, Teams and Storage; a
person's page has their role, grants and removal; Add a
person (or a grant) and New team are pages of their own. Not done: naming
a single thing (a repository, folder or album) for a grant, as services do
not yet name the things organisations own (a grant's thing shows a short
id); renaming a team (the record has no renaming); taking someone's role
away while keeping their grants ("No role" for a role holder).

Spaces (`web/space.js`; docs/design/app.md, Spaces): `org` `spaces` gives
the person's own space, then families, then the other organisations, each
with the services they reach, and the current one; the last is the `space`
setting. Home, Files and Git show the current space's services; organisations
own no files or repositories yet, so theirs show the empty states, and there
is no Photos screen. Search looks everywhere, each result marked with its
space, with a filter to one. The header's switcher is built
(`kit/header.js`, `switcher`) and held off (`SWITCHER` in `app.js`) until
its look is chosen.

## Apps on and off

- The account's choice (Settings, Apps) is `.commonty/apps` in its storage;
  this device's copy is in `settings.json` beside the remembered space, in
  the clear like it, so Home draws before anything is read. Files never
  lists `.commonty/`.
- Nothing runs on its own yet that turning an app off could stop: Games,
  Computers and Sites report theirs once they are built.

## Handoff, 2026-12-09 (Git home, Home arranging, idle, ordered push)

- Shipped in app 0.10 (published, Android included): instant Git home,
  Settings' fleet sections, idle without polling, change-aware storage sync,
  Home arranging. Ordered public push merged (#131), ships in 0.11.
- #141 (status read from memory): the Intel Mac's SIGILL was hidapi. It
  schedules its one IOHIDManager on the run loop of the thread that first
  enumerates; once that thread ends, the next enumeration adds a source to a
  dead run loop (CoreFoundation's `_CFAssertMismatchedTypeID`, a ud2; found
  with lldb on macos-15-intel). The status asked for a security key on
  whatever thread read it. Every key use now runs on one thread that never
  ends (authn/src/hid.rs), and the status reads the last answer from memory.
- HomeDrag flake (>50 ms once in ~13 walks): arrange.js reads each tile's
  layout box only at a drag's start and after the order changes, never per
  pointer move; the walk drags there and back ten times and holds the slowest
  under 50 ms (3-4 ms measured beside four busy CPU loops). The walk lets the
  tiles' slide finish before each aim: the drag places by layout, so aiming
  at a tile mid-slide put Git after Mail.
- Local walk: `bash .../scratchpad/sub3/walk.sh` (photos-open devenv, wrapped
  xvfb-run, nix dbus config, appindicator in LD_LIBRARY_PATH).

## Handoff, 2026-12-10 (Git repositories open cold)

- A repository's page answers from its copy before the client is asked
  for (`crate::git::before_client`, `Local::quick`); docs/design/git.md,
  Pages, has the before and after.
- The walk reaches no other host (`walk.rs`, `local_only`): its commands
  are its own, the updater does not start, Git refuses any host but this
  machine (`commonty_git::local_only`), and the walk's git world has no
  git site (`World::local`). A proxy in the environment was tried first:
  WebKit's processes took it too and Photos' first paint went from 60-90
  ms to 107-223 ms on CI. Before this, a walk asked the real
  git.commonty.org for the talk of the walk's repositories, again on every
  redraw, and the updater asked for real releases.
- The other UI tests (`--frame-test`, `--door-test`, `--agent-test`,
  `--tv-test`) open Home on the real commands, and Home asks for every game's
  cover ahead: those are the walk's made-up ones in all of them. What would
  still ask another host through `commonty_app_device::outside::may_ask`
  (covers, whether a service answers) is refused before its name is looked
  up, and turns the test red with the address in its output.
- `WALK_SKIP=Mail,Photo,Video,Files` leaves steps out of a local walk (the
  local walk has no GStreamer, so Photos stops the page). The test agent
  must be on PATH: `cargo build -p commonty-git -p commonty-git-testing --bins`.

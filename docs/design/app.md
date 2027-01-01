# App

Status: built in part, on Linux, Windows, Mac and Android. What is and is
not yet is listed at the end.

The Commonty app is the only way to open private things. Public things work in
any browser, with no app and no account.

## Why an app

Whoever serves a web page's code can change it, and a changed page can read
what it decrypts. Big services either read your data, trust their own servers
for their web version, or (Signal) offer apps only. Our servers are boxes in
people's homes, so private things open only in code installed on the device.

## How it works

- Tauri 2, one codebase for Linux, Windows, Mac and Android, all four from the
  start. iPhone is the same code, built and tried in the simulator first
  ("iPhone: the spec"): giving it to people needs a paid Apple account.
- Private pages show in the app's own window. There is no local web server
  for the window: nothing for a website or another user to reach. The one
  exception is Passwords' server for the Bitwarden apps (passwords.md, The
  in-app server): on loopback only, every address under a secret only this
  device's Bitwarden apps are given, the other end's user checked where the
  system tells, web pages' origins refused. It answers nothing of the
  window's and is off until the person sets Passwords up.
- The pages are part of the app. Boxes send only encrypted data. The page
  never holds a key: it asks the app to decrypt what it shows.
- The device's key is kept where the system allows: the TPM on Windows and
  Linux, the login keychain on Mac (the Secure Enclave needs a paid Apple
  account), the Android keystore.
  A secret longer than 128 bytes (Passwords' keys) is sealed under a key of
  its own in the same file, and the TPM seals that key (`keystore/src/long.rs`).
- The app makes its own encrypted connections to the boxes, directly where it
  can (in the house now, through routers later) and through the relay where it
  cannot. No system VPN.

## Using it

- It opens on a home screen of your things. A new device offers sign-in or
  joining with an invite.
- It unlocks once a sitting (accounts.md, Signing in).
- An unlock waits only for the key store's own check (on the admin's
  laptop a TPM unseal, about 0.75 s), the device's own files, and the users
  service saying this device is still the account's (at most 1.5 s; a slower
  answer comes behind Home and locks the app if it says removed). Home draws
  from what the device holds; the boxes are tried, synced and learnt behind
  it, and a device the boxes say was dropped locks as at any sync. No
  screen waits for that sync, or for an upload: it draws from what the
  device holds (storage.md, Reading on the device), the network refreshes it
  behind, and the screen is told when something changed. A walk check
  holds every screen to drawing before any box answers.
- The users service away, dropping or late is a normal state: the account
  shows as the users log kept on this device last had it, and a question
  that failed never reads as "there is none". It is asked again after 2 s,
  doubling to 5 minutes, until it answers or the app locks; the answer is
  drawn with no lock and unlock, and locks the app if it says removed
  (`app/device/src/e2e_unlock.rs`).
- Idle, the app leaves storage alone (2026-12-09: a 30-second loop on one
  idle desktop, public CI's look at every pull request, listed and read
  David's whole space on two boxes, about 23,000 Cloudflare requests a day).
  It syncs every 10 to 15 minutes (a different wait each time), at once on a
  new network, and never while locked or while its window is behind
  others. Pull requests are looked at for CI jobs with that sync, not on
  their own; jobs already queued or sent are moved on every 30 seconds,
  asking nothing while there are none. A Git page looks at the boxes again
  only when the person opens it with the window shown, at most every 30
  seconds a repository, never when it is drawn again for an answer that
  changed; a push, commit or new repository through the app marks its pages
  to be read again at once. A test drives a day of the loop and
  holds it to one storage read in any five minutes (core's sync.rs). A
  sync moves no catalog when nothing changed: each device's catalog has a
  mark beside it naming what it holds (`index/<device>.<change key>`), one
  list reads the marks, and only a catalog whose mark moved is read; a
  device's own is sent only when it changed, or an hour on, and not to a
  box where another device's catalog says the same already, so one change
  is written once however many devices take it in (storage's client.rs). Still to come: a box's hint over a socket, so a change shows
  sooner.
- It runs in the background and starts with the computer, quietly in the tray,
  each with a setting to turn it off. While locked it can still save and
  upload: new files are encrypted to the account's public key, which needs no
  secret, and nothing is read until it is unlocked.
- On a computer one copy of the app runs: a second start brings the first
  one's window up and ends (`app/device`'s `instance.rs`). When the first
  does not answer within 2 s, the second says so in a window and offers to
  end it, only for a process of this same program.

## Spaces

Decided 2026-12-05 (David).

- A space is the person's own things, or one organisation's (accounts.md,
  Organisations). The header's switcher shows the current space's name and
  icon, always, so nothing lands in the wrong one; its menu lists the
  person's own space first, then their families, then their other
  organisations, a group with nothing in it left out.
- The switcher is on every screen, Home included. Choosing a space scopes
  Home, Files, Git and Photos: only that space's things, and only the
  services the person has there (a contractor with Git in Acme sees Git
  alone).
- Search looks in every space by default; each result says which space it
  is from, and a filter narrows to one.
- The last space is remembered per device.
- Settings is the person's own, outside spaces: organisations are managed
  from its Organisations tab (accounts.md, Organisations).
- Later: a view across spaces (notifications, recent activity), from the
  same menu.

## Apps

Decided 2026-12-08 (David): most people will not want every app.

- Settings, Apps lists every app this build has (Mail, Files, Photos, Movies, Git,
  and Games, Computers and Sites once they are built), each with its icon,
  name, a line on what it is, and a switch. All are on to start with.
- Off: the app leaves Home, search and its own screens (a link to one goes
  Home), and its background work stops on the account's devices (Mail's
  new-mail notifications and push address on phones; mail is still taken
  in). Nothing is deleted: data, servers and sites are kept, and turning it
  back on restores it as it was. The confirmation says exactly that, and
  when something of the app is still running (a game server, a site) it
  asks whether to stop it or leave it running.
- The choice is the account's, not the device's: a file in the account's
  own storage, sealed like any other, that every device syncs; each device
  keeps a copy so Home draws at once, and the later choice per app wins
  when two devices change it.
- A choice's time is held to at most five minutes past the reading
  device's clock, so a device whose clock runs fast cannot pin it.
- An organisation hides apps in its space for everyone in it (Files and
  Git today; Mail and Photos are each person's own). It is one of its
  settings, in its signed record (accounts.md, Organisations): a `hide`
  change, which only its owners and admins may make, as with its other
  settings; a member or someone with a grant, even Write on everything, is
  refused by the same rules on every device and at the users Worker.
  Changing the other settings never changes what is hidden. Settings,
  Apps shows each organisation the person manages under its own heading.
  Hiding grants and takes away nothing: the apps' things stay as they are.
- Toggling is instant: Home is drawn from the choice at once and the app
  saves it behind (the walk holds Home to 100 ms on a slow network).
- Home's apps are arranged by hand (David, 2026-12-08): pressed and dragged
  with a mouse or a pen, or held a moment with a finger first (so the page
  still scrolls), the others sliding aside as it passes; from the keyboard,
  Alt and an arrow key move the focused app one place (the arrows alone move
  between apps), said aloud to screen readers. The order is the account's,
  a second file beside the choices (`.commonty/home-order`), synced and
  sealed the same way, the later order winning; apps turned off keep their
  places. Drawn at once, saved behind (`kit/arrange.js`; the walk holds
  a drag to 50 ms).

## Fonts

Decided with David 2027-01-01. One set of fonts for every app, as there
is one of emoji: Photos' text and collages, Pages, the PDF editor.

- **The app's own look stays as it is**: Public Sans and IBM Plex Mono. The set is
  for what people make.
- **About thirty families**, each there for a reason: plain sans and serif, rounded,
  condensed, typewriter, handwriting, brush, poster, comic. Chinese has at least
  a sans, a serif, a handwriting and a poster one; Japanese, Korean, Arabic,
  Hebrew, Cyrillic and Greek at least a sans. A letter a font lacks is taken from
  one that has it, the same one on every device.
- Only fonts under the SIL Open Font License or as free, each with where it comes
  from, its version, licence and hash, as `core/pdf/fonts/README.md` has them.
- **One file draws everywhere.** The window and the Rust that writes the file
  (photos-render, pdf) read the same font, so what is exported is what was
  seen. A test draws each font in both.
- **Small ones come with the app; large ones when first used.** A Chinese font is
  several MB. It comes from Commonty's own release files, checked against its
  hash, and then stays on the device. Nothing is asked of a font company or
  another server.
- **A person's own fonts** can be added as files, are kept sealed in their space and
  are on all their devices. They are read as hostile files: bounded, by the
  Rust reader first, and refused if it can't read them.
- What was made names its font. A device without it says so and shows the nearest,
  and changes nothing in the file.
- One picker (`app/web/shared/fonts`): each name in its own letters, search, recent
  ones, and the ones that hold what is typed first.
- For agents: `fonts.list`, and a font's name wherever text is set.

As built (`core/fonts`, its README.md lists each font with its source, version, licence
and hash; the device's part is `app/device/src/fonts.rs`):

- A font is named by its id (`playfair-display`), a person's own by its hash
  (`own-<hash>`). The bytes are in the Rust alone: the window asks for a file when something is
  written in it, and draws it in the same way as the rest.
- A letter the font lacks is looked for in Inter, Heebo, Cairo, then Noto Sans SC, JP and
  KR, in that order on every device; with Japanese letters in the words, JP stands before SC. What
  nobody here has is left out and said, with the large font that would draw it.
- A font not on this device is drawn in the first of its kind that came with the
  app, and that is said; what names it is not changed.
- Words are laid out and painted by one function for every app: lines, weight, sides,
  room between letters and lines, a curve, an outline, a shadow, a ground.
- A person's own font is one file of their storage, `.commonty/fonts/<hash>.<weights>.<name>`:
  there is no list beside it, so nothing is joined and nothing can disagree.
- `fonts.list` is answered to a program allowed Photos, where text is set today; the CLI has it
  as `commonty photos fonts`.
- Not yet: the large fonts are listed with their hashes, and asking for one says that it is
  not to be had until their release (`fonts-1`) is put up. Pages and the PDF editor have no
  picker yet.

| Threat | Met by | Tested |
| --- | --- | --- |
| A font file made to harm | read by safe Rust first: at most 30 MB, every letter's outline bounded; only then kept or given to the window | `a_hostile_font_is_refused_or_read_and_never_brings_it_down` |
| Whoever serves the large fonts gives another file | size and hash are in the app; a file that is not it is never written | `a_large_font_is_kept_only_when_it_is_the_lists_own` |
| The export draws other letters than were seen | the same file, and both held to the same drawing | `what_each_font_draws_is_what_the_window_was_held_to`, `tests/window/fonts.mjs` |
| The next person at this device has one's own fonts | read from sealed storage, held for the sitting alone; the window lets its faces go | `a_persons_own_font_is_kept_sealed_found_after_a_restart_and_taken_away` |

## Emoji

- The letters every device has are a list in the window, with one search and one
  picker for every app (`app/web/shared/emoji`).
- **A person's own**: any picture with a name, made once and used in every app.
  The list is one sealed record of the account, `.commonty/emoji`: for each, its
  name, who added it and when (rules: `app/core/src/emoji.rs`). Two devices'
  changes are joined name by name, and what a later version keeps in it stays.
  A record that cannot be read is never written over.
- Each picture is an ordinary file, `.commonty/emoji-pictures/<id>.png`: made at
  most 128 pixels wide by the window, and refused by the app unless it is a
  small PNG.
- **In a text** it is its name between colons, `:party_cat:`, with a mark that
  names the picture. What cannot draw the picture shows the name: an older
  version, an export, another program. A page keeps a copy of each picture it
  uses with its own files, so it has it wherever the page goes, and also when
  the person takes the emoji out of the list.
- A version from before this shows the name and keeps the mark when it saves the
  page; the record and the pictures are not its files, and it leaves them alone.
- In a text kept as Markdown (`shared/editor/text.js`) it is a picture with that
  name, `![:party_cat:](its place)`. The copy goes where the text's pictures go,
  so whoever reads the text sees it. An app that gives the editor a place for
  pictures (`attach` and `image`) has them; any other offers letters alone.
- **In a mail** the text and the draft keep the name alone. Sending puts each
  picture the text names inside the message, as a part of its own beside the text
  as HTML, so any mail program shows it; Commonty draws it in the text. A picture
  that cannot be read then stays a name: no mail waits for it.
- Not yet: a family's or an organisation's own.

## The editor

One text editor for every app (`app/web/shared/editor`): the lines, the "/"
menu, Markdown as it is typed, the bar over chosen words, lists, checkboxes and
tables. An app gives it a host; what is kept, and where, is the host's.

- `editor.js` is the editor of a page's lines. Pages is its host: every change
  goes to it as an edit of one line.
- `text.js` is the host for a text kept as **Markdown**, for all other apps:
  `textEditor({ value, label, hint, small, onchange, onleave, open, fail,
  attach, image, offers, choose })` gives `{ el, value, focus(where), empty() }`.
  `el` goes into any element; the full form keeps 32px free at its left for the
  handle of a line, `small` is the form for a comment. `textView(markdown,
  { open, tick, image })` is the text as it reads: a checklist's mark pressed
  gives the text with that one mark changed.
- **What nobody changed comes back letter for letter**: a line keeps the
  Markdown it came from, and the space around it, until it is edited
  (`lines.js`). What Markdown has and the editor has not stands as it is
  written. The kit's reader and this go by the same rules (`kit/mdparts.js`).
- The "/" menu has what the text can hold: in Markdown no page, database,
  callout, toggle or colour, and files only where the host takes them
  (`attach`).
- A key the text has no use for goes on to the element around it: Ctrl+Enter,
  Esc when nothing of its own is open, Tab outside a list. One it used does not.
- It stores nothing, and a lock empties every text there is, with its undo.

Tests: `tests/window/editor.mjs` in a real window, and those beside the files.

## Getting it and updating

- Releases are on GitHub, beside the OS's: OS releases are tagged `v0.N`, app
  releases `app-v0.N`. Each finds its newest release through a signed file in
  the release tagged `index`: `os.json` for boxes, `app.json` for the app.
  Neither relies on "latest" or GitHub's API
  ([publishing](../internal/releases.md)).
- A page on commonty.org offers the right download for each system. Each
  release's fingerprints are in the signed release and on that page, for the
  first install.
- The app updates itself. An update is installed only if it is signed with the
  release key, which is kept offline, and newer than what is running (Tauri's
  updater, version 2.12 or later, with signed versions required). The page
  inside the app cannot start or change updates.
- Android: the APK is downloaded from the release and installed by the
  person, outside any app store. Updates are checked the same way, in the
  app's own code, and handed to the system's installer, which asks the
  person to confirm each one. The APK is also signed with the app's own APK
  key, kept offline: Android installs an update only if the same key signed
  it.
- Mac and Windows warn once at the first install, because the app is not paid
  for with Apple or Microsoft: "Open Anyway" in System Settings on Mac, "More
  info" then "Run anyway" on Windows.
- An AppImage is replaced whole: the new one is written beside it and renamed
  over it, so a cut leaves the old app or the new one.
- Going back from a version that does not start: [app-way-back.md](app-way-back.md)
  (designed, not built).

## Uploads on Wi-Fi only: the spec

Decided with David 2027-01-01. Photo backup has such a switch of its own already, on from the start;
this is for the whole app and isn't built.

- Settings, This device, on a phone: **"Upload only on Wi-Fi"**, on from the start. It is one rule in core,
  asked before any file is sent, in every app: a photo added by hand, a file, a film, a song, an attachment, a computer's
  work on the phone's behalf, and reading back what was sent.
- Photo backup follows it. Its own switch goes, so that there is one place, and a phone where
  that one was off starts with this one off.
- **Small changes still go**: a favourite, a caption, a note's text, a mail's words, settings, sharing. They are a few
  KB, and holding them would leave the other devices behind. Files over 256 KB wait.
- What waits is saved on the phone, sealed, and shows as waiting for Wi-Fi where its app shows
  uploads, with **Upload now** for that one thing. A mail with a waiting attachment says so before it is sent.
- A network the system calls metered counts as mobile data, a phone's hotspot included.
- Moving from Wi-Fi to mobile data stops a file under way at its next part, and it goes on from there.
- Agents and the CLI ask the same rule.

**Done when** a test counts the bytes sent over a metered network in every app, with the switch on, and finds only
small changes.

## iPhone: the spec

Decided with David 2027-01-01, not built.

- **Built now, given out later.** The iPhone app is the same code as the other four. It is
  built and run in Apple's simulator on GitHub's Macs, with made-up data, without an Apple
  account. The paid account comes when the app is good enough to hand to somebody.
- Apple's fee waiver is for registered nonprofits, accredited schools and governments, so it
  is not counted on.
- **In this order, and no further for now:**
  1. The app builds and opens in the simulator, and GitHub checks that on changes to the app.
  2. Sign-in, the device key, unlocking, and the connection to the boxes.
  3. Photos, with backup and the share sheet.
- Other apps show as far as the shared screens carry them. What cannot work on an iPhone is
  not offered there: the coding agent, hosting, programs of other makers.
- An iPhone app starts no helper programs. What runs as a process of its own elsewhere
  (models, video tools) runs inside the app or in one of Apple's extensions, or is left out.
  Hostile files then lose the wall a process gives, so each such reader says what bounds it.
- The device key sits in the Secure Enclave, and nothing that opens private data goes into
  iCloud's keychain or a backup.
- Backup with the phone locked uses Apple's upload extension for photo libraries (iOS 26.1).
  The same rules hold as on Android: only chosen folders, and a choice applies once it
  shows as saved.

Only a real iPhone can show backup overnight, the Secure Enclave, battery use, and the
private connection as the system runs it. Until then these count as not tested.

## Programs on this computer

Settings, Developer settings lets programs in a terminal use the app's
unlocked session, as ssh-agent lends SSH keys: `git clone
commonty://<owner>/<repo>`, `commonty files …`, `commonty mail …`. Off by
default, turned on with the PIN, every program asked about the first time
and every risky step asked about each time, all of it ending when the app
locks. The design is agent.md.

## The window's web process

The page runs in WebKit's own process, which can end under the window (the
system ends it for memory, WebKit or GStreamer fails in it).

Until 2026-12-23 nothing was done about it: wry, which makes the window,
ignores WebKit's `web-process-terminated`, and the window stayed a blank grey
one, the app running behind it, until it was closed (shown on Linux by
killing the process under the smoke check).

- The app listens (Linux, `tauri/src/webprocess.rs`), says why in its log
  (`web process terminated: Crashed`), and loads the page again. The page
  asks the app for its status as at any start, so a locked app shows its
  lock and an open one its home: the screen the person was on is lost, never
  the session, and nothing is unlocked by this. The other systems' engines
  name their own events (WKWebView's content process, WebView2's process
  failure) and are not done.
- A page that keeps dying (a film that kills it every time) is loaded again
  three times in a minute, then left, and said in the log.
- A page whose process lives but which does not answer (a film's player
  waiting for good) is no end WebKit tells of. The app asks it for a word
  every 5 seconds; one that gave none for 20 is ended and loaded again, within
  the same limit. Not while the page holds something it could not save, nor
  while it asks the person something itself, nor in the walk, which has to
  see a hang.
- Threats: a loop of restarts (the limit, a unit test); the restart as a way
  round the lock (the lock is the app's, not the page's: a fresh page asks
  status and gets "locked"); a page only waiting for the person taken for a
  hung one, and what was typed lost (the exceptions above, a unit test).
- Test: `smoke` kills the web process once the page has loaded and passes
  only when a page asks again (`SMOKE_WEB_PROCESS_ENDS`, `check-native-ui.sh`),
  and again with the process stopped instead (`SMOKE_WEB_PROCESS_HANGS`).

### The walk when the page stops answering

`check-native-ui.sh` records, for each window it runs: the web process each
second (`<case>-webprocess.log`: its pid, state, size; when it is gone, the
kernel's line and its core's name `core.<thread>.<pid>.<signal>`), and when a
page stops answering the web process's state first and its threads' stacks
(`<case>-stacks.log`), with a core of it read as text
(`<case>-hung-core-<pid>.log`). A web process that dies leaves a core, read
as text at once (`<case>-core-<pid>.log`). The system libraries have symbols
only where Ubuntu's ddebs hold the installed build (libwebkit2gtk
2.52.6-0ubuntu0.24.04.1 has them, .2 did not on 2026-12-24).

### A playing film hangs the window (found 2026-12-23)

Run 51403854527 (walk 3, PlayerStop) was not a crash: its web process was
alive, its main thread in a GStreamer state change, the video sink's thread
parked in WebKit waiting for the page to draw a frame. In a web process with
no threaded compositor WebKit's video sink waits for the main thread to draw
each frame (`MediaPlayerPrivateGStreamer::triggerRepaint`, the "non AC"
case), and a pause, a seek or a buffering stop on the main thread waits for
the sink: both wait for good (WebKit's own comment on `cancelRepaint`, its
bug 170003, says the compositor case cannot).

The walk's `WEBKIT_DISABLE_DMABUF_RENDERER=1` leaves the web process
without its compositor (no ThreadedCompositor thread in it); without that
variable it has one, as in people's windows. `WALK_FAR_SEEKS=n` repeats far
seeks and pauses of a playing film in one window and says if the page stops
answering. Counts, in sessions of 400 far seeks under CPU load: with the
variable, 3 sessions of 6 hung (after 225, 75 and 50 seeks; 1550 seeks);
without it, 0 of 6 (2400 seeks), and again 0 of 6 with the final tree.

The variable stays in the walk, because without it the walk, composited by
software GL on a computer with no GPU, misses the Movies steps' budgets (100
ms for the first paint and for a seek): first paint 182 to 243 ms and seek
172 to 188 ms, against 36 to 49 and 83 to 90 ms with it (3 walks each, an
idle 4-CPU VM; with the picture drawn on the CPU, `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`,
first paint 41 to 51 but seek 188 ms; and one llvmpipe thread, 130 ms). A walk
on a computer with a GPU, or a faster software path, drops the variable: it
refuses nothing now, and `WALK_FAR_SEEKS` is how to prove the player there.

With the variable, a walk's player hangs in far seeks about once in 500 (the
stacks say it: main thread in `gst_element_change_state` or
`gst_pad_push_event`, the video sink's thread parked in WebKit). Counted
again on 2026-12-26, 300 far seeks a window: with it 5 windows of 8 hung (four
at a time), without it 0 of 8 (2400 seeks, two at a time). So the player's
steps, which seek in a playing film and have none of those budgets, are walked
in a window of their own without the variable (`WALK_PLAYER=only`, log
`walk-player.log`), and the others with it (`WALK_PLAYER=apart`); a test holds
that the two leave no step out.

It is WebKit's own order, not one the page can avoid: it changes its player's
state by itself once a seek's picture has come (one hang), and flushes the
playing film for the seek (another), while the sink waits for the page.
`WALK_BACK_SEEKS=n` repeats the shortest path found, right after the player
opens: a seek whose stream begins during a long append, then the bar on and
back before the next stream has begun.

Photos' tiles are decoded by the page, never in a worker (photos.md,
Browsing), and the walk keeps the variable set.

## Errors

Every error the app shows (a toast, a notice, a field, a page that did not
load) has a small Copy details button, and the last 20 are in the person's
menu under Recent errors until the lock. One way for all: `app/web/kit/failure.js`.

- Copied, as plain text: the message, an id, the time, the app's version and
  commit, the system, the screen, the command with the names of its fields,
  where our sources say the message, its causes and the page's stack.
- The message is copied in the app's own words. The build collects every text
  of our sources with its file and line (`app/core/src/phrases.rs`); the app
  matches a message against them (`explain`), and what stood in a hole is "…".
  A message that matches none is left out, and the copy says so. This also
  gives the place an error comes from without a change where it is raised.
- `explain` is refused while locked like every command, so an error on the
  sign-in or lock screen is copied without its message.
- The app is asked for its words when an error is copied, not when it is
  shown, and holds none of them after: reading them all is the slow part.
- An error nothing on the page caught is under Recent errors too.
- A service or a box that did not answer is one line everywhere, "No
  connection"; what the app said of it is in the copy alone. The app marks
  such an error where the asking failed (`core/accounts/client/src/away.rs`),
  and only `failure.js` reads the mark; no words are looked at. A box slow
  because it is at work for this device (a sync, a big file) is not marked.
- Try again beside it asks the same once more, of what was picked then. With
  something typed on the page the same button is pressed instead, so the text
  is read as it stands. What nobody pressed has none in a toast.

Threats, each with its test:

| Threat | Held by |
|---|---|
| A file's, photo's or member's name in what is copied | only our own texts are answered: `nothing_of_a_persons_comes_through` puts awkward names in every hole; `app-errors` marks every field, presses every button of every screen and reads what is copied |
| What was typed (a PIN, a password) in what is copied | a command's field names alone are kept; `app-errors` |
| Names on the lock screen, from an error still showing or one that comes late | toasts, dialogs and the kept errors go when the app locks, is signed out, or has no account or screen lock; an error belongs to the time the app was open when it was asked, and after it nothing late is kept or said; `app-errors` |
| A long or hostile message (a server's) keeps the app busy | at most 2,000 characters and 200 looks; the same Rust test |

Not yet: the app's log, with the error's id in its line.

## One look

Every screen is built from `app/web/kit`: its parts, its colours and its font
sizes (`kit.css`). `test_web.py` refuses a new control made by hand, a new
colour, a new font size and a new error dropped without a word. A real
exception says why in a comment on its line. What stood before is counted in
`.github/tests/web_had/`, a file for each folder, and a count only falls.

A list to pick from is `kit/picker.js`: it opens beside what was pressed, is
typed into to narrow it, and takes one or several. Projects' issue rows,
picked bar and issue page set their fields with it. What a thing's property is
now, pressed to change it, is `c-property` (`kit/property.js`): with its name
beside it, or `compact`, a symbol alone. For several things that differ it is
`mixed`, and the list has a dash at what only some have.

A property in a row, on a card or in a bar is a small symbol that opens its
list, not a labelled field: `compact`, or `bare`, a chip with its symbol and
value. What it is and its key stand in the tooltip (`key`; `keys` at a
`c-iconbutton`). A line of a menu can lead to a menu (`items`) or a list
(`list`) of its own, so what can be set on a thing is in its menu too, each
line with its symbol and its key. A `c-select` opens the same list, on a touch
screen the system's; it too can be `compact`.

Every script read before login makes the start slower. The parts no first
screen needs are in `kit/late.js`, which `app.js` asks for once a screen is
drawn; an element drawn before its part is there is built when it comes.

An app's settings are a `c-settings` (`kit/settings.js`), over the window's
whole width: its sections in a list on the left, the picked one on the right;
one section alone has no list. A row takes its card's whole width too: its
words begin at the left, what changes it ends at the right, so nothing is left
empty beside it. Many rows get a search field, which goes to the row itself:
each section says in `find` what is on it, by the names that stand there, and
`widths-window` checks that they do. The arrow and Esc go back; on a phone the
list comes first and a section opens over it.

A page of settings, or of any sections, is a `c-sections` (`kit/sections.js`)
and has no width of its own: its sections lie in two columns where two of
480 px fit, and in one below that. Fields that would stand in a narrow strip
are a `c-fields`. `widths-window` measures every app's settings at 1280 to
2560 px and at a phone's width; a new page of settings is added to it.

## Crash reports

Decided 2026-12-19 (David), for the privacy policy too: no usage data or
analytics, ever. Crash reports only, and off until the person turns them on.

- Settings, This device: "Send crash reports", off to start with, and one
  sentence: what is sent is the app's version, the system's version and
  where in the app's code it failed, never files, names or anything the
  person wrote.
- Off, nothing is caught, written or sent, and reports waiting are dropped.
  On, the app catches its own panics and native crashes (a signal on Linux,
  Mac and Android, an unhandled exception on Windows, an uncaught Java
  exception on Android) and writes the report on the device, at most five
  waiting.
- A report holds the report's format, the app's version and build commit,
  the system (Linux, Windows, Mac or Android), its architecture and
  version, the kind (panic, crash, java), the message, where in our source
  it failed and the stack: offsets into the app's own program (an admin
  reads them against the same commit's build) or, from Java, our own
  classes' methods and lines. No device, account, time, file, name, title,
  message, key or path.
- Messages are scrubbed in the app, and the Worker refuses what slipped
  through. Text written into the code with no values in it (Rust hands
  those over as fixed text) is kept. A message with values keeps only Rust's
  own words, numbers up to six digits and punctuation; each run of anything
  else (quoted text, paths, addresses, links, keys, names, titles) becomes
  "…". A source location keeps only the path inside our repository, or
  inside a library's own folder. A Java exception keeps its class, never
  its message.
- A service that has not forgotten what it held ten seconds after a lock
  makes the app close itself, so that locked is true (`app/device/src/hooks.rs`).
  It counts time awake only, writes what was typed to the disk first, and the
  lock screen says which service it was. With the setting on it is a report
  too, of the kind panic, with the service's name.
- The next start shows the report exactly as it would go, with Send and
  Don't send. Once the person has seen one it also offers Always send:
  later reports go without asking, until Settings turns it back.
- Sent with no account, key or device name to `crash.commonty.org`
  (`workers/crash`). The Worker never reads, stores or logs the sender's
  IP address: it reads no connection header or `request.cf`, writes no
  log line, and its Cloudflare logs are off. It checks the shape, keeps the
  report with the day it came (the same report that day is counted, not
  kept twice), deletes every report 90 days after its day, and takes at most
  1,000 a day.
- Only admins read them: `commonty crash list`, signed with an admin key
  as the alerts service's orders are.

## Must hold

- The window runs only the app's own code: a content policy allowing only
  itself, talking only to the boxes, no outside frames.
- The window can ask the app for a few narrow things, and nothing else. No
  remote page gets any.
- Tested on real Windows and Mac machines (GitHub's runners, free for public
  repositories), not only under Wine or an emulator.

## Open

- Synced folders, which services come first, photo backup: with the services.

## Built and not yet

Built (`app/NOTES.md` has where it differs from this page):

- The window, its content policy and its narrow calls.
- The device key in each system's key store: TPM, login keychain, Android
  keystore.
- Per-device keys, and saving while locked.
- Locking with the computer on Linux, Windows and Mac, and when idle.
- Boxes over the network: directly in the house, through the relay
  otherwise.
- The catalog sealed at rest.
- The signed updater, with the release key.
- The signed release index (`app.json`).
- Tests on GitHub's Windows, Mac and Linux runners, and an Android compile.
- The Android app: an APK built with Nix, reproducibly, released with the
  others and signed offline; installed by download, updating itself through
  the system's installer. A test installs it on an Android emulator, starts
  it and walks signing in and the phone's screens.
- On Android: the device key in StrongBox where the phone has one, reading
  a new device's QR code with the camera, saving and attaching mail files
  through the system's dialogs, a "new mail" notification, and Git that
  reads repositories without git (gitoxide; phones only read).
- On Android the app locks when the phone locks. With the phone unlocked
  and the app off the screen it stays unlocked for the idle window (at most
  30 minutes), so it syncs meanwhile, then locks. Its screen is kept out of
  the recent apps while it is unlocked.
- "New mail" on Android at any time, the phone locked or the app not
  running: the mail service wakes the phone through UnifiedPush with a
  message that says nothing but that mail came (email.md, "You have mail" on
  phones), and the phone shows "New mail". It needs a UnifiedPush
  distributor app on the phone (ntfy, or any other).
- Before revoking a device or way in, adding one, or changing the password,
  a phone checks the person with its own prompt (fingerprint, face or PIN),
  bound to a keystore key that works for one use after it.
- Developer settings (agent.md): programs on this computer through the
  app, the commands put on PATH, the questions, Stop.
- Signing in (accounts.md, Signing in): sign-up with an invite, joining by
  code with the approval on a device already in, security keys, passkeys
  (Windows, Android), a password, the recovery key, revoking, and the
  account's ways in on the home screen. The window gained one command,
  `manage`, for what an unlocked device does to its account.
- The inbox (email.md, Reading), through one more command, `mail`:
  attachments, HTML mail in a sandboxed frame that runs only the app's
  fixed click script, never the email's (the audit holds the page to it;
  the content policy allows that script by its hash and images only as
  data the app decoded), sent mail. Saving an attachment, attaching files
  and opening a link go through the system's own dialogs and browser,
  called from Rust; the window names no file or address.

- Settings, Apps: apps on and off for the account, on every device, and
  hidden in an organisation's space by whoever manages it.
- Crash reports (Crash reports above): the switch, off to start with; the
  panic hook, signal handlers (Linux, Mac, Android), the unhandled exception
  filter (Windows) and Java's handler (Android); the report shown before it
  goes; `workers/crash` and `commonty crash list`.

Not yet:

- Scanning a new device's QR code with the camera on computers: there the
  approving device types the code.
- Security keys and passkeys on real hardware (stand-in key in the tests).
  On Android, id.commonty.org names the app's APK key for passkeys
  (`/.well-known/assetlinks.json`, served by `workers/assetlinks`).
- The download page on commonty.org.
- Showing a box that is away.
- Synced folders, photo backup, the other services: with the services.
- The iPhone app: later.

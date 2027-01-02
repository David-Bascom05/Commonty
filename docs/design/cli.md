# Per-service CLI access

Status: switches and levels built (2026-12-15); the new services' commands
(Movies and the additions below) are next. Builds on agent.md: the same
`commonty` command, socket or pipe, program identity, lock rules and hard
allow-list at the edge.

David's request: "In developer settings, I want to make it so that you can
turn them on by service. Every service has a CLI that can be enabled or
disabled so that agents or apps can use it."

## Settings, Developer settings

```
Let programs on this computer use Commonty      [on/off]   PIN to turn on, puts the commands on PATH (as today)
Services                                                    shown only while the switch above is on
  Git        [off]
  Files      [off]
  Mail       [off]
  Photos     [off]      what each program reaches is still chosen when it is allowed (photos.md)
  Movies     [off]
  Computers  [off]
  Games      [off]      once the Games app is built
  Sites      [off]      once Sites is built
Programs                                                    as today: who used what, when, Stop
```

- One switch per service the app has, every one off to start with. A
  service whose app is off in Settings, Apps is shown off and greyed, with
  "Off in Apps"; turning the app back on does not turn its service on.
- Turning a service on asks nothing more (the PIN was asked for the switch
  above). Turning it off ends that service's connections at once.
- Turning the top switch off keeps the services' choices for when it is
  turned on again; while it is off nothing is served anyway.
- Upgrading: a device with Developer settings already on keeps Git, Files,
  Mail, Photos and Computers on (what it served before), so pushes and
  scripts keep working; Movies and anything new start off. Turning
  Developer settings on afresh starts every switch off.

The switches are kept with the remembered programs (agent.md,
Remembered): in `agent/kept`, under its MAC and generation, so a program of
this user that edits a file cannot switch a service on. A copy sits in the
settings file (`services`) so a service that is off is refused without
waking the app; once unlocked, the kept switches decide. A list that cannot
be trusted (its key missing or of another generation, its MAC wrong, or
the list gone once storage had a generation) is every switch off. Never in
the account and never synced: each computer decides for itself.

## Levels

David, 2026-12-15: "allow all reads", "allow reads, ask for writes", "allow
everything", and "ask every time", per program and per service; safe
things just work (`commonty computer list` asks nothing once the terminal
is allowed). Security review, the same day: never silent access.

- A program never allowed in a service is asked once, reads too: "<Program>
  wants to use <Service>", with Allow and Deny and its level from now on
  chosen in the question. The Allow is remembered (agent.md, Remembered),
  and its level with it, in one write: only while the program is still
  allowed (a Stop or a lock after the answer keeps neither), and always,
  Default too, so the newest choice replaces an older one. A run asked at
  Ask every time keeps nothing and shows no level to choose.
- A program said no to is refused, reads and changes, at every level, until
  the app locks.
- Once allowed, its level decides:

```
Ask every time                  each run asks, reads too; risky steps ask too
Allow reads only                reads; every change refused
Allow, ask before risky steps   reads and changes; risky steps ask every time (the start)
Allow everything                nothing asks, risky steps neither
```

- Every request is a read or a change (`Request::writes`); a change is
  anything that adds, alters, removes or sends, and an SSH login (it opens
  a shell on the computer). Risky steps (deleting, a force-push, sending
  mail, making public, Trash) ask every time below Allow everything.
- Photos still asks what a program may reach (photos.md) with its Allow.
- A browser with Passwords still asks when it goes through many sites or
  logins, and for a login's PIN (extension.md, Safety).
- Developer settings lists each program with its level in each service it
  used, and Stop. A level is kept with the program (agent.md, Remembered);
  a changed level ends the program's connections at once, so it holds from
  the next request. A connection's level is read after the program is
  found allowed, under the lock a level change is written under, so one
  admitted on the old level is always cut. Stop forgets the program, its
  Allow and its levels.
- Photos keeps its grant: at Ask every time it is asked once, as below Ask,
  and its risky steps ask every time.
- A list that cannot be trusted makes every program Ask: a level set to
  ask is never lost to a deleted key.

Reads: `git.repos`, `git.list`, `git.fetch`, `git.lfsDownload`,
`git.runs`, `git.checks`, `git.runOutput`, `git.releases`,
`git.releaseDownload`, `git.packages`, `git.packageDownload`,
`git.caches`, `git.actions`, `git.actionUpdates`, `files.list`,
`files.get`, `mail.list`, `mail.read`, `photos.list`, `photos.get`,
`photos.text`, `photos.export`, `photos.export.zips`, `photos.export.state`, `photos.albums`, `fonts.list`, `photos.memories`, `photos.looks` with no change,
`photos.collages`, `photos.stickers`, `translate.text`, `computers.list`, `computers.reach`,
`computers.key`. Everything else is a change.

## What must allow a request

All of these, every request:

1. Developer settings on.
2. The service's switch on.
3. The app on in Settings, Apps (the account's choice).
4. The app unlocked.
5. The program allowed in the service (asked once, remembered; a no
   refuses everything), and its level: at Ask the run's own Allow; at Read
   no change.
6. A risky request's own Allow, below Allow everything.

1-3 are read at `hello` (the settings file's copy), before the unlock
window comes up: a service that is off never shows a question and never
wakes the app. Once unlocked they are read again from the kept switches,
at the start and in `Server::still` at every phase, so a switch turned off
mid-connection ends the next request and any transfer under way (Turning
it off also cuts its connections at once). The refusal names the setting:

```
Movies is off for programs on this computer. Turn it on in the Commonty app:
Settings, Developer settings, Movies
Movies is off in the Commonty app: Settings, Apps, Movies
```

The command exits with its own code (3) for a service that is off, so an
agent can tell it from a refusal by the person or a lock.

Modelled in Lean (`proofs/model/Agent/Edge.lean`, `leveledEdge`): a service
switched off serves nothing; a program said no to runs nothing; below Ask a
request, a read too, runs only for a program allowed in the service, at Ask
only on the run's own Allow (Photos: on its Allow); at Read nothing that
changes runs; below All a risky request runs only once confirmed; nothing
reaches an account action. `Agent/Authorization.lean`, `keepLevel`: a level
chosen with an Allow is kept only while the program's ticket is live, so a
Stop or lock after the answer keeps none, and the newest choice wins.

## The services and their commands

Existing commands stay as they are (agent.md, the CLI's usage). New
requests are marked `+`. "asks" means the app's confirmation every time.

Git (as today, plus what the Git screen does that git itself does not):

```
git list | public | private | describe | delete (asks)
git runs | run-output | run-delete (asks) | checks
git releases | release | release-download | release-delete (asks)
git packages | package-publish | package-download | package-delete (asks)
git caches | cache-delete (asks) | actions | action-updates | action-update (asks) | action-add (asks)
+ git issues <repo> [--open | --closed] | issue <repo> <n> | issue-new <repo> --title (body on stdin)
+ git comment <repo> <n> (stdin) | issue-close <repo> <n> | issue-reopen <repo> <n>
+ git pulls <repo> | pull <repo> <n> | pull-new <repo> <from> <into> --title | pull-merge <repo> <n> (branch protection decides, as in the app)
clone, fetch, push and Git LFS through git-remote-commonty, as today
```

Files:

```
files list [<folder>] | get <name> [<file>|-] | put <file> [<name>] | delete <name> (asks)
+ files info <name>           size, changed, versions kept
+ files move <from> <to>      a rename; over an existing name asks
+ --in <organisation> on each: an organisation's shared Files, by the person's own grant there
```

Mail (outside addresses stay later, as in email.md):

```
mail list | read <id> | send (asks)
+ mail attachment <id> <n> [<file>|-]
+ mail mark <id> [--read | --unread] [--spam | --not-spam] [--label <l> | --unlabel <l>]
+ mail aliases                list only; making and switching aliases stays in the app
```

Translate (as built, translator-app.md, Translating in every app): a text on
standard input, in the person's own language or in `--to`. Its switch has no app:
the Translate app may be off. It reads nothing of the person's and begins no
download.

```
translate [--to <language>] [--from <language>]
```

Photos (as built, photos.md; nothing new):

```
photos list | find | get | import | export (--all asks) | albums | people | collages | collage | stickers | fonts | album-add | album-remove | edit | looks | trash (asks)
```

Across apps (as built, search.md): each app is asked by itself, and needs its
own permission. One that is off or refused is named on standard error; the others
answer. In Photos, a program given some albums finds their photos alone, and
hears the name of no other album.

```
find <words>... [--in files,mail,photos] [--limit <n>]
```

Movies (all new; the same rules as the Movies screen: Write to add, rename
or remove in a family library, progress always the person's own):

```
movies list [--films | --shows] [--search <text>] [--watching] [--my-list] [--in <organisation>]
                              titles: id, name, year, kind, episodes, progress
movies info <id>              details, and per video (each episode): id, length, where stopped, watched
movies import <file or folder>... [--show] [--name <title>] [--year <y>] [--in <organisation>]
                              each file streamed with its path under what was named
                              ("Show/Season 1/x.mkv"); the app names, groups and matches it
                              as the Import screen does; the same bytes again add no copy;
                              sidecar subtitles beside a file come with it
movies rename <id> <name> [--year <y>] [--no-match]       fix a match
movies export <video> [<file>|-]                          the original, streamed
movies remove <id> (asks)     to Trash; emptying Trash stays in the app
movies restore <id>
movies position <video>                                   where the person stopped, of how long, when, on which device
movies position <video> <seconds> | --watched | --unwatched
movies rate <id> <1-5 | none>
movies my-list <id> --add | --remove
```

Computers:

```
computer list | ssh <name> | connect <name> (as today)
+ computer show <name>
+ computer create <name> [--size <preset>]     within the allowance, as the screen
+ computer delete <name> (asks)               to the bin, as the screen; purge stays in the app
+ computer restore <name>
```

Games (when the Games app is built; the owner's or Manage rights, as
games.md):

```
games servers | server <id>
games start <id> | stop <id> | save <id>
games console <id>            the live output, to standard output
games command <id> <line>     one console or RCON line
games players <id> | kick <id> <player> | ban <id> <player> (asks)
games worlds <id> | rollback <id> <save> (asks)
games mods <id> | mod-install <id> <mod> | mod-remove <id> <mod>
```

Sites (when built): `sites list | deploy <site> <folder> | logs <site> |
delete <site> (asks)`.

Calendar, Contacts and Chat are not in this app yet; each gets its service
and switch when its app is built, with the same verbs (list, show, add,
import, export, delete asking).

## Never through the CLI

- No service hands out a key: no account key, device key, storage or
  library key, no PIN, password or recovery key. `computers.key` is the
  device's SSH public key and `computers.sign` signs only one SSH login for
  it (agent.md); no other request signs anything a program supplies.
- No Passwords for programs: what it would serve is secrets. The one
  exception is a known browser that itself started our command for our
  extension: one site and one login at a time, after a press
  ([extension.md](extension.md)). There is no command for it.
- Account actions stay app-only, as agent.md lists: devices, passkeys,
  members, invites (including game guests), boxes, organisations' members
  and settings, Settings itself (no request turns a switch on).
- Emptying a Trash, purging a computer, deleting a mail alias.

## Building

A command is a row of the table in `app/agent/src/commands.rs`: `commonty`
takes no verb and no option that is not there, and prints its help from it.
An option a command does not have is refused before the app is asked
anything (`app/agent/tests/cli.rs`).

Per service, as agent.md says: requests and their edge checks in
`app/agent/src/proto.rs`, the name in `Service`, answers in the app (a
`*_agent.rs` beside the service, as `photos_agent.rs`), the command in
`commonty-cli.rs`. The switches: `services` in the device settings
(`device.rs`), `Backend::service_on`, checked at `hello` and in `still`;
the rows in the Developer tab. The Lean model's authorization gains the
switch as one more condition, with a theorem that a service switched off
serves nothing. Tests: the agent test turns a service off mid-connection
and sees the next request refused with the setting's name; each new
request has an edge test and a `--agent-test` case.

Order: switches first (they guard what exists), then Movies, then the
additions to Files, Mail, Git and Computers; Games and Sites with their apps.

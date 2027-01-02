# Developer settings: the app as a local agent

Status: built (`app/agent`, `app/tauri/src/agent.rs`, `core/git/remote`),
on Linux, Windows and Mac; Android has no terminal and no agent. What is
and is not yet is listed at the end.

This page covers how programs in a terminal on the member's own computer
use Commonty: `git clone commonty://david/notes`, `git push`,
`commonty files …`, `commonty mail …`. The app does it for them, as
ssh-agent and 1Password's SSH agent do for SSH, for every service.

## Why

The terminal's commands once kept a device key of their own in a file, a
second device on the same computer. The app keeps its key in the system's
key store (TPM, keychain) and opens it with the PIN (app.md). Now the
terminal borrows the app's unlocked session instead:

- No key on disk. The key never leaves the app: the app encrypts, signs and
  talks to the boxes itself, and hands back only results.
- One device per computer, one PIN, one lock. Locking the app or the
  computer stops the terminal too.
- The member sees and stops what uses the account, program by program.

## Using it

1. Settings, Developer settings: "Let programs on this computer use
   Commonty", off by default. Turning it on asks for the PIN (the key
   store's own check on systems without one), then puts the `commonty`
   command and git's `commonty://` support (`git-remote-commonty`,
   `git-lfs-commonty`) where the terminal finds them. Nothing to type: no
   page shows a command.
2. In a terminal: `git clone commonty://david/notes`, `git push`,
   `commonty files list`, and so on. Locked, the command waits and says
   "Unlock Commonty to continue", the app's unlock window comes up, and the
   command goes on after the PIN. If the app is not running, or Developer
   settings is off, the command says so and stops; it never falls back to
   keys on disk.
3. Each service has its own switch, off to start with (cli.md). The first
   time a program asks for a service, reads too, the app shows "<Program>
   wants to use <Service>", the program's path under it, its level from now
   on (cli.md, Levels), and Allow and Deny. Allow,
   for a program known by its file (Who is asking), is remembered on this
   device until Stop or Developer settings is turned off, across locks and
   restarts (Remembered); for one known by its process it lasts until the
   app locks. Deny lasts until the app locks. Either covers that program
   and everything it starts, however often it runs meanwhile.
4. Risky steps ask every time, saying what they do: a force-push (the branch
   and how many commits it replaces; moving a tag is one), deleting a
   branch or tag with a push, making a repository public, going private
   while losing Git LFS objects no box gives back, deleting a repository,
   deleting a file, sending mail (to whom, the subject, and the member an
   alias reaches).
5. Developer settings lists the programs that used Commonty, which services
   and when, with Stop beside each one allowed now. Stop ends its
   connections and its approval. Locking ends every one.
6. Never from outside the app: devices, passkeys, security keys, the
   password, the recovery key, removing ways in, "Is this you?", members,
   invites, boxes, the PIN, any account action. Those answer "Do this in the
   Commonty app".

## What a program may ask

A hard allow-list at the agent's edge, the way the window's `git` command
is checked (`app/core/src/git.rs`). A request is one of these, every name
in it checked, or it is refused before anything else runs. There is no way
to name anything else: an account action is not a request the agent can
parse, so no check stands between it and the app's other code.

```
git.repos                                    the member's repositories
git.list      { repo }                       refs, as git-remote-commonty lists them
git.fetch     { repo, have: [pack] }         the packs this clone has not taken in
git.push      { repo, updates, listed }      + one pack: the new commits
git.lfsUpload { repo, oid, size, draft? }    + the object's bytes; a draft release's file
git.lfsDownload { repo, oid, size }          the object's bytes
git.public    { repo }                       asks every time
git.private   { repo, loseMissing }
git.describe  { repo, description?, topics?, defaultBranch? }
git.delete    { repo }                       asks every time
files.list    { prefix? }
files.get     { name }                       the file's bytes
files.put     { name, size }                 + the file's bytes
files.delete  { name }                       asks every time
mail.list     { unread?, sent?, spam?, label?, text?, limit? }
mail.read     { id }
mail.send     { to, subject, body }          asks every time
photos.list   { view?, album?, from?, to?, text?, kind?, person?, looks_like?, limit?, after? }
photos.get    { id, what }                   the photo's bytes (original, edited, screen, grid)
photos.text   { id }                         the words read in the photo, each line with its place: foreign text
photos.import { name, size, taken?, place?, caption?, album? }  + the file's bytes
photos.export { album?, from?, to?, text?, all? }  the ids; all alone asks every time
photos.export.zips { to, album?, year?, size? }            zips into a folder; asks every time
photos.export.state                                        how far it is, and what could not be read
photos.albums
photos.collages { of?, as?, page? }          the collages, templates and sizes; `of`: one whole; `as`: that one as jpeg, png, pdf or mp4
photos.collage  { of?, ids, template?, size?, title?, set? }  makes one of these photos, or changes `of`
photos.cutout { id, selection, outline? }    what is selected, kept as one of the person's stickers
photos.stickers                              the stickers for collages and Markup
fonts.list                                   the fonts text can be set in (app.md, Fonts); allowed with Photos
photos.memories { day? | from, to }          the memories of a day, or the best photos of some days
photos.video  { from, to, title?, size? }    + the music's bytes; the video's id
photos.albumAdd    { album, ids }
photos.albumRemove { album, ids }
photos.trash  { ids }                        asks every time
photos.select { id, selection?, how?, <what> }  something in a photo selected; + its picture
photos.select { id, selection, cutout: true }   what is selected by itself, a PNG
photos.edit   { id | ids, was?, preview?, to?, another?, <tool>: {...} }  its tools by name, saved as a copy; + the picture with preview
photos.restore { ids }                       only what this program itself moved to Trash since the unlock
photos.favourite { ids, on }
photos.archive { ids, on }
photos.hide   { ids }                        asks every time
photos.looks  { change? }                    the looks; or make, import, rename or delete one of the member's own
photos.faces  { id }                      the people in a photo or a video by place, never by name
photos.similar { kind?, limit?, skip? }      the groups of Clean up, which is best and why they are together
photos.compare { ids }                       what is known of each, and how sharp it is
photos.propose { keep, go }                  shown in Clean up, where the person alone approves it
photos.edit   { ids, preview?, date: { at, sure? | first | shift | zone | file | right | undo }, place: town | { lat, lon } | null }  photos-dates.md
photos.edit   { id, was?, motion: { effect: loop|bounce|null, trim: [ms, ms]|null, sound } }  how a Live Photo's film plays, on the photo itself
translate.text { text, to?, from? }          the text in another language, made on this device
computers.list                               the member's computers
computers.reach { name }                     its .internal name, and whether only through the app
computers.connect { name }                   this connection carried on to its SSH port
computers.key                                this device's SSH public key
computers.sign  { data }                     one SSH public-key login by that key, signed
```

`commonty computer ssh <name>` (docs/design/compute.md, Remote computers)
runs the system's `ssh` with a one-off ssh-agent socket the command serves
in a folder only the user reaches (`app/agent/src/sshagent.rs`): it offers
the device's key and has the app sign each login, so the key never leaves
the app, which signs only a public-key login (RFC 4252) by that key. On a
device joined to the member's network through the system, ssh goes to
`<name>.<member>.internal`; otherwise through `ProxyCommand=commonty
computer connect <name>` (host keys kept under the `.internal` name): that
command's own connection to the app, once `computers.connect` is answered,
is carried by the app's own network stack to the computer's port 22, so
nothing listens on the loopback, nothing is saved in the network settings,
and the way ends with the ssh session. Only this user reaches the agent's
socket (its folder is theirs alone and the app checks the caller's uid).
Both commands pass bytes with plain reads and writes: Rust's `io::copy`
splices between a socket and ssh's pipes, and the login then stalled with
an answer held unread (found 2026-12-14). Not on Windows yet (its ssh takes
a named pipe for the agent, and the app's pipe cannot read and write at
once).

Photos is scoped: allowing a program Photos, the person also chooses
"Read" or "Read and add", with "Edit photos" or without, and the whole
library or some albums; the gate
keeps that choice with the approval and the app answers within it alone
(photos.md, Programs and services).

Checks at the edge: repository names as git.md has them; refs as git's
own rules and Commonty's (branches and tags only); Git LFS oids 64
lowercase hex and sizes at most 5 GB; pack names as storage names them;
file names as storage takes them, and always the person's own: a name in a
folder called like an app's is the person's folder (files.md, Names), so an
app's own files are reached only through its service;
mail ids as the inbox makes them; an address as mail.md takes one; text
lengths bounded. Each frame is at most 1 MB, a request's JSON at most
256 KB.

Adding a service is one step in each of three places: its requests in
`app/agent/src/proto.rs` (the enum and its checks), its name in
`Service`, and its answers in the app (`app/tauri/src/agent.rs`). The Lean
model's list of requests grows by the same names.

## How it talks

- Linux: a Unix socket, `$XDG_RUNTIME_DIR/commonty/agent.sock`, in a folder
  the app makes 0700. The app reads the caller's uid and pid from the
  kernel (`SO_PEERCRED`) and refuses any uid but its own before reading a
  byte. No `XDG_RUNTIME_DIR`, no agent.
- Mac: the same, in the user's own temporary folder
  (`confstr(_CS_DARWIN_USER_TEMP_DIR)`, 0700), with `getpeereid` and
  `LOCAL_PEERPID`.
- Windows: a named pipe, `\\.\pipe\commonty-agent-<user SID>`, made first
  (`FILE_FLAG_FIRST_PIPE_INSTANCE`) with an ACL that grants the user's SID
  alone, refusing remote clients. The app checks the caller's token is the
  user's and takes its PID (`GetNamedPipeClientProcessId`). The command
  checks the pipe's server is a process of the same user before it sends
  anything, so another user cannot answer in the app's place.
- Android: no terminal, no agent.
- Frames: one byte for the kind (a JSON request or answer, a piece of data,
  the end of data), four for the length, then the bytes. Data goes in pieces
  of at most 1 MB, so a 5 GB Git LFS object is never whole in memory.
- A connection starts with `hello { version, service, interactive }` and
  then carries requests for that service only. A command from another app
  version is told to update.

## Who is asking

The program is read from the kernel, never from what the command sends:
the caller's executable (`/proc/<pid>/exe`, `proc_pidpath`,
`QueryFullProcessImageNameW`), and its parents in turn. git starts a new
process for each remote and each Git LFS transfer, and an editor's
background fetch is a new git each time; 1Password's agent asks again for
each one, which its users dislike. So the program is the first parent that
is not git's own plumbing or a shell:

- Passed over: `git` and its helpers (`git-remote-*`, `git-lfs`), Commonty's
  own commands, and the shells and launchers in between (`sh`, `bash`,
  `zsh`, `fish`, `dash`, `env`, `xargs`, `nohup`, `cmd.exe`,
  `powershell.exe`, `pwsh.exe`, `conhost.exe`, `OpenConsole.exe`, …), but
  only the files installed where they belong, by canonical path: those
  names on PATH and in the usual install folders (`/usr/bin`, Nix
  profiles, Git for Windows, System32), the shells `/etc/shells` lists,
  everything in git's own `--exec-path`, and the copies the app put on
  PATH. On Linux and Mac a file this user can write, or in any folder on
  the way this user can write (sticky or not), is never passed over,
  wherever it is listed, and as root everything counts as writable; the app's
  own copies in `~/.local/bin` count only while they are byte for byte the
  app's. A program elsewhere that calls itself `git` or `bash` is a
  program, asked about on its own. (Homebrew's folders belong to the user,
  so a Homebrew git is asked about each time it runs; Apple's and the
  distributions' are not.)
- The first other parent is the program: the terminal, the editor, the
  script's interpreter.
- If the walk reaches the system or session itself (pid 1, `systemd`,
  `launchd`, `explorer.exe`, a process of another user, or one it cannot
  read), the program is the highest shell it passed: a service's own shell,
  never every service of the session.
- For Passwords the rule is another and stricter: only a known browser, and
  only when it is itself the parent of our command, with nothing between
  ([extension.md](extension.md)). Any other program is told to do it in the
  app, and nobody is asked.

A program is its file and that file's bytes: the path, and the SHA-256 of
the executable the process runs (on Linux read through `/proc/<pid>/exe`,
the kernel's own handle, so a file put at the path since is not what is
read), never its process. Run again, it is the same program and is not
asked again; another file with the same bytes, or other bytes put at the
same path, is another program, asked about on its own. A file is hashed
once while unchanged (its inode and ctime, which this user cannot set
back). These are known by their process instead (pid and start time),
and asked about on each run:

- Interpreters and hosts (`python`, `node`, `perl`, `ruby`, `java`,
  `osascript`, `wscript`, the dynamic loader, …): what they run is a
  script, so allowing the file would allow every script, and the script
  named in argv is what the process itself says.
- Shells and launchers, and git (`sh`, `bash`, `zsh`, `fish`, `busybox`,
  `env`, `xargs`, `nohup`, `cmd`, `powershell`, `git` and its helpers, …):
  each runs whatever it is told. Known by name as installed too
  (`bash5.2`, `ksh93`, `busybox.static`, `mksh-static`), and any file
  `/etc/shells` lists, by canonical path, whatever it is called. A `sh`
  that is a link to busybox is busybox, as the kernel names the file it runs.
- A process being traced (a debugger can change what it runs), or on Linux
  one in another mount or user namespace (its paths may name other files
  than they do here), and any process whose state cannot be read.
- On Mac, where the bytes can only be read by path after the process
  started, a file this user could replace (anything outside the install
  folders, or writable by this user): a file put at the path since would
  answer for it. Files only an administrator can write are hashed and
  remembered, their times not this user's to set.
- On Windows, every program: whether this user can write a file there is
  in its DACLs, which the app does not read.

David accepted the residual risk of remembering other programs by their
file (2026-12-11), and of same-user injection with it: a program
remembered this way can still load code that is not its file's (a library
put in through the loader's environment, a plug-in from the user's folder,
another program of the same user attaching to it where the system allows),
and no denylist of such ways is ever whole, so none is kept beyond the
cheap checks above. The alternative, remembering only Commonty's own command, would ask
about every terminal and editor on each run.

A program not installed where programs are
(system folders, Nix's store, Program Files and System32 on Windows, none
of them writable by this user) is named in its question with
where it is, "kitty (from /home/d/.cache/x)", since any file can name
itself after a program the person trusts. An approval covers every run of
that program and everything each starts, until the app locks or Stop in
Developer settings.

What this does not stop, and no local agent does: a script run inside an
allowed terminal is the terminal; another program of the same user that
types into the terminal or reads the app's memory through the system's
debugger rights. The approval is a check against surprise, not a wall
between programs of one user. Known ways around it, all needing a program
of the same user already running:

- Windows lets a program start another under any parent it can open
  (`PROC_THREAD_ATTRIBUTE_PARENT_PROCESS`), so a program of the user's can
  start the real git as a child of an allowed editor and be served as that
  editor. Linux and Mac have no such call.
- A program can connect and then become a shell (`exec`) before the app
  reads who it is, or start git under a shell and leave it to the system,
  which shows the question as the shell's.
- Developer settings' on or off is in the app's settings file; a program of
  the user's that turns it on there still gets every program asked about.

## Remembered

David, 2026-12-15: `commonty computer list` asked in the app on every
run. The program was the same each time (the terminal, by its file and
bytes); the Allow was not. It lasted the sitting, and closing the window
locks, so each run after it was a new sitting and a new question.

- An Allow for a program known by its file (path and SHA-256) is kept on
  this device in `agent/kept`, with which services and, for Photos, what
  it may reach. Later sittings take it at the connection's start without
  asking (`Backend::remembered`), into that sitting's approvals: locking
  still ends every approval and connection, and nothing is served while
  locked. A program known by its process is never kept.
- The file carries a MAC under a key sealed to the device key
  (`agent/key.sealed`), opened once a sitting: a program of this user that
  writes the file cannot add itself, and a file that does not check is
  nothing kept. The list never leaves the device.
- Sealed with the key is a generation, which must equal the one kept in
  the account's sealed storage (`.commonty/agent/<device>`, which Files and
  the Files service never reach). Every Stop and turning Developer settings
  off raises that one and seals a new key with it, so no older list checks,
  and no older key either: an older list put back, with or without its old
  key, is nothing kept. A key missing, or of another generation, is nothing
  kept, and only a fresh Allow begins a list again, under a new key. Any
  error reading the stored generation is nothing kept: the program is asked.
- Developer settings lists kept programs with the others, Allowed, with
  Stop: Stop forgets it, and its next run is asked again. Turning
  Developer settings off forgets every one.
- Stop and turning off fail closed: when the forgetting cannot be made
  final (storage unreachable), every kept program is forgotten and the
  error is shown; turning off stays on until the list is cleared. Stop
  forgets from the list even when the door is not open.
- Reading a kept Allow and taking it into the sitting, keeping an Allow,
  and Stop hold one lock (`Server::remembering`): a Stop never falls
  between them and is undone.
- Residual: a program of this user that puts back every one of the
  device's files and the storage client's own, while the device is
  offline, can bring back an Allow Stop removed. It still never gets
  past a risky step's own question, nor a lock.
- At most 100 programs are kept; the oldest goes first.
- Risky steps still ask every time (Using it, 4).

## Locked, and asking

- Locked: nothing is served. A command at a terminal (`interactive`: its
  error output is a terminal) is answered "Unlock Commonty to continue",
  the app's window comes up on its unlock screen (once while it stays
  locked), and the command waits, up to 10 minutes. One in the background (an editor's fetch) is told at once
  that Commonty is locked, and nothing comes up.
- The window shows one question at a time. Asking is limited by the
  program's file, not its process (a program that starts itself again and
  again is one program): one question waiting; at most 3 a minute said no
  to or left unanswered, then refused without asking for a minute (Allow
  does not count, so a person pushing and publishing is never held up); at
  most 20 a minute for all programs together; at most 16 waiting in all.
  An unanswered question is Deny after 2 minutes. The window comes forward
  only for the first question showing, and Allow works only a second after
  a question appears, so a click meant for something else is not an Allow.
- Deny lasts until the app locks too, so a background fetch is not asked
  again and again.
- Locking (asked, idle, the window closed, the computer locking) ends every
  connection, every approval and every denial at once, never waiting on a
  program's request; the app lets go of the key as soon as a write under
  way finishes, so no repository is left half-written, and nothing it
  read is sent. Both read and write callbacks recheck a pending lock after
  acquiring the device mutex, so work queued before the lock request is
  refused too. This does not cancel an external write already in flight or
  undo bytes already delivered; it closes IPC and prevents further dispatch.
  Admission and each backend phase reconcile consent with the current unlock
  epoch directly, even if polling missed a lock and unlock. A Stop increments
  that program's revocation revision: allowing it again cannot revive an old
  request. Cancellation during confirmation aborts the whole request, including
  ordinary refs in a push that also contains a dangerous update.
  The synchronous backend carries its original request authorization through
  thread-local scope; each device-client phase rechecks it after acquiring the
  mutex. Git checks again after freshness sync before publication. Work already
  handed to an external system may finish; it is not rolled back. New backend
  threads must explicitly carry authorization rather than inherit a default.

## Git through the app

- `git-remote-commonty` and `git-lfs-commonty` do only what needs the
  clone: run git in it (`pack-objects` for a push, `index-pack` for a fetch)
  and read and write its Git LFS files. Everything with a key is the app's.
- A push sends the app its new commits as one pack, made against the refs
  the app listed (never thin). The app takes it into its own copy of the
  repository (`git index-pack`, which checks every object's hash), and
  decides everything there: fast-forward or forced, how many commits a
  force replaces, which refs it deletes, the file limit, the Git LFS objects pointers name. It
  then writes the pack and the signed records as before (git.md). Nothing
  the command says about the commits is believed.
- A fetch: the app reads the repository's packs from storage or the boxes,
  checks them against the hashes their names carry, and sends those the
  clone has not taken in.
- The app keeps, per repository, every record that checked out and the tip
  it last saw (git.md, Rollback), device-wide, in its own folder.
- Git LFS: an upload is written to a file in the app's folder, checked
  against its oid, then stored; a download is read and checked by the app,
  then checked again by `git-lfs-commonty` against its oid and size before
  git-lfs takes it.
- Owner: the address's owner must be the account the app is signed in as.
  There is no `commonty-git name` any more; the app knows.
- Turning Developer settings on sets git-lfs's filters for the user
  (`git lfs install --skip-repo`) when git-lfs is here and nothing sets
  them, as `commonty-git name` did.

## Where the commands go

Turning it on copies the app's own `commonty`, `git-remote-commonty` and
`git-lfs-commonty` into:

- Linux: `~/.local/bin`.
- Mac: `~/.local/bin`.
- Windows: `%LOCALAPPDATA%\Commonty\bin`.

That folder goes on the user's PATH where it is not already: on Windows the
user's own PATH (`HKCU\Environment`, with the change announced); on Linux
and Mac a marked line in `~/.profile`, `~/.bashrc`, `~/.zshrc` and
`~/.zprofile` where those files are (Mac: `~/.zprofile` is made when
missing), taken out again when it is turned off. Only files the app put
there are ever replaced or removed: a `commonty` it did not put there is
left alone, and turning on says so.

The copies are kept in step with the app: each start with the setting on
puts them back if they differ (an update), and turning it off removes them.

## Must hold

Modelled in Lean (`proofs/model/Agent/Edge.lean` and `Authorization.lean`):

- No request from outside the app reaches an account action: every request
  the edge admits is one of the listed services' requests, and none of
  them is an account action.
- Nothing is served while locked: a locked app admits no request; locking
  leaves no approval, no denial and no connection. A remembered Allow comes
  back only into an unlocked sitting, for its own program and service
  (`admit_locked_nothing`, `admit_only_kept`).
- A request is served only for a program allowed for its service, and a
  risky one only after its own Allow.
- Missed polling cannot preserve stale consent; Stop followed by reapproval
  cannot revive a pending confirmation or an older request phase. Idle expiry
  and pending locks refuse work after it acquires the device mutex.

These are decision models, not extracted proofs of the agent's Rust or of
kernel IPC, thread scheduling and external effects. `Authorization.lean` maps
its transitions to `Gate::session/current/stop`, `Server::still/confirmed`, the
request scope, `Device::client_inner`, and Git's phase/publication checks. The
agent regressions exercise missed polling, Stop/reapproval, Developer-off and
scope unwinding; the Git regression checks cancellation of a mixed push. The
existing device regressions exercise pending locks and queued idle expiration.

## Decided

Picked while building (2026-12-05), for David to review:

- The member's command is `commonty`, the name David gave it. The admin's
  command (`core/cli`) is also `commonty`; they never meet on a member's
  computer, but on the admin's they would. Renaming the admin's to
  `commonty-admin` is the suggestion.
- Deny lasts until the app locks. Allow is remembered (Remembered), for a
  program known by its file.
- A background command never brings the unlock window up; only one at a
  terminal does.
- The programs list lives in memory: it starts with the kept programs
  (Remembered) and the rest come as they ask.
- Files never reach `mail/` or `git/`: mail and repositories have their own
  services, with their own asks.
- A file through `files.put` is at most 4 GB; `files.get` reads it whole in
  the app first (storage's own read), so the largest is what the app can
  hold.

## Built and not yet

Built:

- `app/agent` (`commonty-agent`): the requests and their checks, frames,
  the socket and pipe on each system with the caller's identity, choosing
  the program, approvals and asking limits, the command's side, and putting
  the commands on PATH. The `commonty` command.
- `core/git/remote`: `git-remote-commonty` and `git-lfs-commonty` as the
  app's clients; the app's side of git (`serve.rs`). The file-key helper is
  gone; its tests reach a test agent over the same socket (`testing`
  feature, never in a build for members).
- The app: Developer settings, the questions, the programs list, the
  unlock window coming up, locking ending everything.
- Tests: the edge, choosing the program, the asking limits; stock git
  through the agent under Xvfb with the real window (`--agent-test`):
  turning it on, clone and push, a locked app making the command wait until
  the PIN, Allow and Deny, a force-push asked, account actions refused,
  Stop, locking ending everything; another user refused (GitHub's Linux and
  Mac runners, with `sudo -u nobody`); the socket and the pipe on GitHub's
  Windows and Mac runners.

Not yet:

- Android: no agent.
- Showing the program's own icon in the question.

# Git

Status: being built (step 1 of Order). The API below is settled; what is
built is listed at the end.

This page covers hosting git repositories on the boxes, like GitHub, with
private repositories readable by their owner alone. It sits on storage
(storage.md): a repository is stored like any other file, encrypted on the
owner's device.

## Goals

- Private repositories that no box can read.
- Public repositories anyone on the internet can browse and clone, with no
  account.
- Built up to what GitHub does: browsing, history, collaborators, issues,
  pull requests, CI.

## How it is built

- Repositories are kept by storage. `git-remote-commonty`, written in Rust,
  hands the Commonty app a pack of the new commits; the app (the device's one
  holder of keys, agent.md) checks it in its own copy, encrypts it and stores
  it. Branches are signed records; a push to a branch that moved since the
  device last saw it is refused, as git does.
- The terminal's commands hold no key: `git-remote-commonty`,
  `git-lfs-commonty` and `commonty git …` reach the running app, which must
  have Developer settings on (agent.md). Locked, a command at a terminal
  waits for the PIN; the app asks before a force-push, a push that deletes
  a branch or tag, going public and deleting a repository.
- The site is `git.commonty.org`. It takes that name from the old system; the
  rest of the old system is left as it is.
- Repositories are named `owner/repo`. An owner is a person, and later an
  organisation.
- Boxes serve the site, through one Cloudflare tunnel every box connects to,
  so it stays up while any box is up.
- On a box, `commonty-git` and its tunnel connector run in `commonty.slice`
  and may be shed when memory runs short (os.md, Memory and hangs): restarted
  with backoff, and while one box's are down the others serve the site.
  Nothing is lost: private repositories live in storage.
- `commonty-git` has a user of its own and sees only what it serves: it reads
  the store through the retention socket, and the key folder, the other sockets and the box's
  secrets are hidden from it (the `git-reach` VM test).

## Public and private

- A public repository is published unencrypted, on purpose. Boxes show it to
  anyone and let anyone clone it. Pushing needs Write on it (Collaboration).
- A private repository is never readable by a box, but for CI its owner
  runs on a box of their own (ci.md). The app decrypts it.
- Private repositories open only in the Commonty app (app.md), on Linux,
  Windows, Mac and Android. iPhone has public repositories in Safari and no
  private access for now.
- A web page never offers sign-in.

### Purging the public copy

Decided 2026-12-14 (David, option 1). A box keeps every write for 90 days
(storage.md, Retention), but public plaintext is outside that keep: when a
repository goes private, its public copy and every retained version of it
leave the boxes once the encrypted copy is safe.

- Safe means the encrypted copy is on the boxes: every file under the
  repository's private name in a bundle whose pieces were placed.
- The device that goes private writes the purge down in its own folder
  (`git-purges/<repo>`) first. When the copy is safe and the users service,
  asked right then, says the private record is the current one, it
  signs the purge and puts it on every box it reaches at once. Otherwise,
  and for every box that has not taken it, the purge stays written down,
  and the device tries it again on each git request and each look at the
  repository in the app, so a box away purges when it is back. Tried again,
  it goes only while the users service says the private record is still
  the current one (for a repository it does not order: every box answering
  and no newer record seen, by the device's own newest number). Unconfirmed,
  it waits; it is dropped only once a newer record is confirmed current.
- The purge names the owner, `git/pub/<repo>/` and the sequence number of
  the private record, signed by a device of the owner's account. A box
  checks the signature against the account it holds for the owner and
  refuses anything else: a purge outside `git/pub/<one repository>/`, for
  another owner's space, unsigned, signed by a key that is no device of the
  account, older than a purge of the same repository it ran, or older than
  the newest public record of the repository it holds (made public again
  since: the box is the last check). Only a record that holds back a purge
  counts there: the owner's, of that repository, signed by a device of the
  account, numbered below 2^40; a record anyone made up holds nothing back. Encrypted data is never purged; it
  keeps its normal retention.
- The box removes the live files under `git/pub/<repo>/` but its records
  (`meta/`, which say it is private), every retained version under it, and
  their content unless another name holds the same bytes.
- Crash-safe on the box: it writes the purge down first
  (`.retained-v1/purging/`), then the content it will remove, then removes,
  then marks it done with its sequence number. A purge cut short finishes on
  the next try or the box's next retention poll; the repository reads,
  private, throughout.
- A device with an old view (the app's look at a repository it holds as
  private) lists what is left in the clear, then asks, and clears and purges
  only while the users service says its private record is current, asked
  again every 2 seconds while it clears, by the clock on the wall too, so
  a device that slept asks again. No answer, or a repository the
  service knows no record of yet, clears nothing: another device may be
  making it public, whose files come before the record that says so.
- A public repository's files deleted while it stays public (a deleted CI
  run's outputs, a release's assets, a cache, a package) are public
  plaintext too. The device puts a history purge naming exactly those
  files' versions (each Git LFS part by its name and hash, at most 4096 a
  purge), signed the same way; each box drops the retained versions named,
  but never one whose file is live with those bytes, nor anything under
  `meta/`, and their content unless another name holds it. Replayed later,
  it drops nothing it did not name. Written down and tried again until
  every box took it; dropped only once the repository is confirmed private
  (its whole copy is purged then), never for want of a record.

### Deleting

- The order is written in storage, so every device of the owner has it,
  before anything is removed, and said by names alone, so it counts where no
  file can be read: `git/.deleted/<repo>/order-<number>`. The number is the
  next multiple of 2^24 past the repository's last record. A public
  repository's record is first ordered private with the users service, as
  going private orders it, so no device writes it in the clear from then on.
- Each box's public files of it are deleted and the versions it keeps purged,
  and `done-<number>-<box>` notes a box that did. Until then nothing of the
  name is read from or written to that box, so whatever it holds is the
  deleted repository's. Each git request and each look at a repository tries
  the rest, from any of the owner's devices, and the app says how many boxes
  have not answered, or that removing it is not finished.
- Its encrypted files are removed once. What turns up after that was saved on
  a device that had not heard: its records are moved to
  `git/.deleted/<repo>/left-<number>/`, packs and large files stay.
- The order stays. A record numbered below it, on a box or in a device's own
  copy, is not the repository, and a device drops such a copy: every push it
  accepted is in storage. A repository made again under the name is numbered
  past the order.
- A private repository leaves the list and can no longer be opened; its
  earlier versions stay on the boxes, encrypted.

### Writing in the clear

Redesigned 2026-12-08 (David): a public push needed every box the device
knew to answer, so one box down or not yet in
stopped every public push. The rule it kept is kept: a device that
missed the repository going private writes nothing in the clear.

- Every repository record (made, described, renamed, going public or
  private) is ordered by the users Worker before it is written anywhere:
  `POST /v1/git/visibility`. The Worker keeps one chain per repository of an
  account, knows the repository only by a hash of its owner and name, and a
  record only by its number, its id and whether it says public. It takes a
  record only from a device of the account, only with a higher number than
  its current one, and signs each place (the record, its index, the place
  before) with its names key.
- Before writing in the clear, a device asks for the current record with a
  fresh random nonce (`POST /v1/git/visibility/read`); the answer is signed
  with the names key over the nonce, so an old answer cannot be replayed.
  It writes only when that record says public and is the newest record the
  device holds (the same number and id). One that missed going private
  holds an older record, or the private one: either way it writes nothing.
  Going private is ordered before anything moves, so every device that asks
  after it sees it.
- So no box needs to answer. A public push goes to every box that answers,
  and must reach one the controller places public Git on now (the
  controller's `git-placement`, by box name; a name matching no box the
  device knows is not used, and with no answer any box does; it names none
  once every box places its own copies, addresses.md). A box that
  was away catches up when a device next looks at the repository
  (`repo::repair_public`): only what the device's checked view references
  is carried, never whatever a box lists: the newest repository record, the
  tip records that check out, and packs whose every object the signed tips
  reach in the device's own copy, each read whole, checked against its name
  and cut into parts by the device. A file a box made up, or a pack a
  force-push left behind, is not carried. At most 256 MB a look (a pack's
  size is known from its parts before it is read; a larger pack is not
  carried yet), and only while the
  device may write in the clear. Large files, conversations and releases
  are not carried yet. Boxes still never talk to each other.
- What this trusts: the users Worker (Cloudflare, the one partly trusted
  place) to keep the chain. A Worker that lies can refuse, delay or answer
  an older head; the device then holds a newer record than it says, or a
  different one, and writes nothing. It can withhold a going-private record
  it took only by holding back the newest place it signed, the same trust
  the access records give it (accounts.md, The access record).
- Repositories made before records were ordered have no chain. For them
  the old rule stands: a clear write needs every box answering, and that
  first write orders the device's newest record. A device that saw every
  box also orders every repository it has and then tells the Worker the
  account is ordered (`POST /v1/git/visibility/migrated`); after that a new
  repository's first record is ordered from any view. Before it, a first
  record saying private is left unordered (an old-rule repository), since
  from a partial view it might not be the newest.
- Not covered: an app from before this release writes records the Worker
  never ordered; a device that holds one refuses to write in the clear, and
  one that does not see it relies on the Worker's chain.
- Modelled in Lean (`proofs/model/Git/Lfs.lean`, `Step.plainOrdered`,
  `St.OrdInv`), with the rules in `commonty_git_core::visibility` property
  tested against runs of devices with partial views.

## Large files

Decided 2026-12-05 (David approved the direction).

- Stock git-lfs, not a large-file system of our own. `git-lfs-commonty` is
  a git-lfs custom transfer agent, standalone (git-lfs's custom transfer
  protocol: JSON lines on stdin and stdout, `init`, `upload`, `download`,
  `terminate`), so git-lfs never asks an LFS server. It ships beside
  `git-remote-commonty`.
- An object is named by its oid, the SHA-256 of its bytes. The agent checks
  a file against its oid before storing it, and every download against it
  and its pointer's size before git-lfs takes it, so a box cannot hand back
  other bytes; a download is cut off past that size.
- Private repository: each object is a file in storage
  (`git/<repo>/lfs/<oid>`), encrypted and spread over the owner's boxes like
  any private data. Nothing of it is plaintext on a box.
- Public repository: each object is written to every box, in the clear, as
  public packs are: parts of 16 MB, `git/pub/<repo>/lfs/<oid>.<parts>.<i>.<part
  BLAKE3>`. Writing needs what a public push needs (Writing in the clear). What a box lists
  never makes a write skip an object: a box can list parts it does not
  hold, so every part is sent to every box, and the storage copy is
  deleted only after. Reading, only sets of as many parts as the pointer's
  size needs are tried. Where a box lists more than one hash for a part,
  each is read and kept only if its bytes match its name; the choices of
  what is left are tried, each box's listing on its own first (so one box
  cannot crowd out another's), then together those boxes that list one hash
  a part, and the whole's
  hash decides; it stops at the first that does, trying listings of one
  hash per part first. The work is bounded and refused, loudly, past it:
  32 hashes listed for one part, 64 parts read to check them, 4 choices;
  a part is read at exactly its length (16 MB, the last what remains) and
  one byte more, and any other length is not the part.
- The box serves git-lfs's batch API for downloads, anonymous, at
  `git.commonty.org/<owner>/<repo>.git/info/lfs`, so a plain `git clone`
  over HTTPS with git-lfs installed gets the files. It serves only objects a
  pointer file in a served commit names (the rule that keeps unreachable
  objects from being served by id), whose parts it read and found to hash,
  whole, to the oid and to the pointer's size. Each part is checked again
  against its BLAKE3 as it is sent, read 256 KB at a time; a part changed
  since cuts the answer short. At most 32 objects are sent at once, 16 for
  one repository and 4 for one client (Cloudflare's CF-Connecting-IP, an
  IPv6 /48 counting as one), a request waiting up to 10 seconds for a slot
  and 503 past that; a client that reads nothing for 10 seconds, or falls
  behind 1 MB/s after its first 10, is let go. Objects (and raw files) are
  sent `Cache-Control: no-store`, so no cache in front keeps one after its
  repository goes private. A batch is
  at most 256 KB and 1,000 objects. A box reads at most 16 GB of parts per
  owner per pass to check them, and 32 GB in all, owners taken in turn from
  a different one each pass, so no owner holds up another's; a check that runs out is
  taken up the next pass, and a set that did not check out is left alone
  for 10 minutes, for that repository only. Uploads there are refused
  (403): pushing needs a writer's key.
- A push whose new commits hold a pointer to an object the repository does
  not have is refused, naming the file (git-lfs uploads before git pushes;
  GitHub refuses the same push). For a public repository "has" means a box
  lists a whole set of its parts (one box keeping nothing blocks no push).
  The agent looks the repository up again before an object's first part,
  every 256 MB and at its end: one made private during a long upload takes
  nothing more in the clear, and that object's parts are taken back.
- Setup is automatic: `git-remote-commonty` sets, in every repository it
  runs for (clone, fetch, push), `lfs.standalonetransferagent=commonty`,
  `lfs.customtransfer.commonty.path=git-lfs-commonty`,
  `lfs.customtransfer.commonty.concurrent=false` and `lfs.locksverify=false`,
  and git-lfs's filters when git-lfs is installed and nothing sets them.
  Turning Developer settings on also sets git-lfs's filters for the user
  (`git lfs install --skip-repo`) when none are set, so a file is taken in
  as a pointer from the first `git add`. The agent is used for
  every remote of such a repository: a repository on Commonty keeps its
  large files on Commonty.
- Limits: a file in git stays at most 100 MB; an LFS object at most 5 GB.
  Objects are never whole in memory: stored and read part by part.
- Going public or private moves the objects as it moves packs: only the
  objects pointers in the repository's own signed commits name (its packs
  are read for them on the device), never what a box lists, each through a
  file in the device's folder, checked against its oid and size before it
  is written anywhere. Going private, an object no box gives back whole
  stops it, naming the objects, and the repository stays public: push them
  again from a clone that has them (`git lfs push --all`), or
  `commonty git private <repo> --lose-missing`
  goes private without them (they are gone): a box can then hold
  going private up only until the owner says so, and nothing is ever left
  in the clear to get there. Issues and pull requests are held to the same:
  a box that does not answer, or a comment it lists that no box gives back,
  stops going private and a new name before anything is changed, and the
  owner may go on without what is missing (in the app, or with the same
  flag).
  The public files go only once the private copy
  is on the boxes, so every other device reads each file in the one place or
  the other; until then the change is written down on the device
  (`git-moves/<repo>`), and goes on after its next sync, also when the app
  was closed. Going public is
  written down on the device (`git-moves/<repo>`) before its record is
  ordered. If it fails, or the app is closed in it, the device's next look
  finishes it when the boxes have the record; otherwise it orders a new
  private record and then clears what was sent. Choosing private does the
  same when the users service has a later record that no box has, every box
  answering. Once private is ordered, the device waits out the 2 seconds
  another device may still act on its last answer, reads what that one did,
  copies back what lacks and saves the rest anew, so a delete that arrives
  later finds an older version; only then it clears. Going public
  reads every pack, record and object back from the boxes, whole, before
  that record is written, sends again what is not there, and only then
  deletes from storage the objects it moved and no others, so an upload whose push has not come yet is
  kept. Renaming copies them the same way; deleting a repository
  deletes them.
- Devices need git-lfs beside git: Linux packages, `brew install git-lfs`
  on Mac, Git for Windows includes it. Android has no git-lfs beside the
  app; large files of a private repository show as their pointer there for
  now. Boxes need no git-lfs: they serve objects themselves.
- The app reads repositories from its own mirror and shows a large file as
  its pointer; its going public or private, renaming and deleting move the
  objects (the same library).
- Modelled in Lean (`proofs/model/Git/Lfs.lean`): what a box serves and
  what the agent accepts hash to the oid, and only objects a served pointer
  names are served; no private object is ever plaintext on a box, and a
  box holds a public copy only while the repository is public or until
  going private reaches it.

## Collaboration

Decided 2026-12-05 (David). Everything GitHub has for working together:
issues, pull requests, reviews, forks, branch protection, notifications.
Partly built (Built and not yet). CI is its own page (ci.md).

### Records

- Issues, pull requests, comments, reviews, labels and milestones are
  signed records beside the tip records, as GitHub keeps them in a database
  beside git. Each issue or pull request is the fold of its records, with
  the property the tip fold has: holding more records never moves it
  backwards, whatever order they came in.
- A pull request's commits are also in git, as `refs/pull/<n>/head`, so
  `actions/checkout` and `git fetch origin pull/<n>/head` work. A box serves
  them for a public repository; the remote helper lists them for a private
  one.
- They are storage, nothing more: no sync of their own. Storage spreads,
  repairs and checks them like any data, so a box that lies can only
  withhold, and the authors' and readers' devices fill what a box missed.
  Public repositories' records are in the clear on the boxes; private
  repositories' are encrypted under the repository's keys.
- Modelled in Lean, as the tip fold is: the fold converges, a box that lies
  can only withhold, no number is given twice, and branch protection holds
  for every reader.

### Size

People write comments without thinking about their cost, so they must cost
almost nothing:

- Compact binary records, never JSON.
- Compressed, with a dictionary shared by all records, so a short comment
  shrinks too.
- No overhead per record: short ids, and records batched, one signature a
  batch, into storage's bundles, never a file each.
- Target (picked, for David to review): a typical comment costs its
  compressed text and under 100 bytes more.

### Numbers

- Creating an issue or pull request needs to be online, as on GitHub. It
  gets its number at once (#42) from a counter Worker: no temporary ids, no
  offline drafts.
- The counter knows a repository only by an opaque id and sees no content.
  It signs each number, and every reader checks that no number is given
  twice; a counter that lies can refuse or delay, never give one twice.
- Comments and other changes are written like any storage write.
- They are signed for the repository's id, so its owner's go with it as they
  are under a new name (a rename that stopped half way is known by that id,
  and renaming again finishes it), and into its encrypted storage when it
  goes private. Those written before it was public stay encrypted while it
  is, and are shown again when it is private. One that another of the
  owner's devices wrote while this went on, or offline under the old name,
  is set aside when that place is cleared and taken in at the next look:
  what was written in private stays private. What other members wrote on a
  public repository is in their own space, under the name it had.

### Who may post

- On a public repository, any member can open issues and pull requests and
  comment, by default. The owner narrows it per repository: collaborators
  only, members they follow, or closed. The owner blocks people, and hides
  or deletes anything.
- A box takes another member's record into a public repository only after
  checking its signature, that the author is a member, the repository's
  rules and the author's rate.
- Guests (the guest account kind, games.md, Guests: here to open issues
  and pull requests only) come later. The design keeps room for them: the
  account kind (accounts.md, Access) and a per-repository "allow guests"
  setting.
  Their records will count against the repository owner's storage.

### Who pays

- A record counts against its author's storage, wherever it is.
- The repository's owner can delete anything on their repository.

### Access

- The access ladder is accounts.md's (Access): Read, Comment, Write,
  Manage, Owner. In Git:
  - Read: clone and browse a private repository.
  - Comment: issues, comments, labels, assigning, closing.
  - Write: push, and merge pull requests, as branch protection allows.
  - Manage: settings, branch protection, who has access.
  - Owner: delete and hand over.
- Collaborators are grants: sharing a personal repository is one grant on
  one thing; an organisation's repositories follow its roles, teams and
  grants (accounts.md, Organisations). A repository can move into an
  organisation.
- A tip record counts when its signer's account has Write in the newest
  access record, not only the owner's devices.
- Storage is the owner's or shared, and a leaver's things go or stay, as
  the organisation is set.
- Removing someone: new keys, older data re-encrypted (accounts.md, Keys
  follow grants), and their forks on Commonty removed, as on GitHub. Only
  copies on their own devices remain.
- Git adds per-folder write rules on top: "only these people write under
  `firmware/`". They only narrow what a rung allows. There is no per-folder
  read: one repository, one set of keys.
- No special kind of account for coding agents. An agent on your computer
  is a program going through the app's Developer settings, approved per
  program. A bot elsewhere is another device with a narrow grant.

### Pull requests

- From a branch, or from a fork. Each push to it is a new revision; reviews
  and line comments name the revision, so they survive force-pushes as
  outdated, as on GitHub.
- Reviews approve, request changes or comment; line comments and
  suggestions.
- Merging (merge, squash or rebase) happens on a device, never on a box,
  and is pushed like any push.
- Clone offers the owner the branch shown as a `.zip` or `.tar.gz`, made by
  git from this device's copy and saved in Downloads.
- A merged pull request offers its owner to delete its branch, while the
  branch stands at the revision that was merged and no open pull request
  uses it. A push after the merge is a revision merged nowhere: the branch
  is then kept.
- Approvals stick to the change, not the commit: a rebase that changes
  nothing keeps them.
- Stacked pull requests from the start: a pull request may be based on
  another. Those above rebase by themselves when the one below changes,
  approvals survive rebases that change nothing, and the bottom one merges
  first.

### Forks

- Like GitHub: a fork is a separate repository under your account, linked
  to the original, with pull requests between them.
- It shares the original's stored data, so a fork costs only what you add.
- A fork of a private repository needs Read on it, stays under the
  original's keys, and is removed when that access ends.
- Built (2026-12-08): forking another member's public repository from the
  app (Fork on its Code page, under the original's name or another). The
  fork's record (`CGM3`) names the original by its owner's storage key, as
  the names log gives it (never the site's word), with their username and
  the repository's name, signed with the rest. A box shows a record's
  `forkOf` only when the names log gives that username the key it names and
  that repository of theirs is served there, so no one claims to be anyone's
  fork. Its branches are the original's as they were, fetched over HTTPS,
  each taken only at the commit the owner's signed tip record names (a box
  serves the records and the owner's account at `/api/v1/repos/<owner>/<repo>/tips`),
  and pushed as the fork's own: for now a fork holds its own copy.
- Pull requests from a fork into its original (New pull request on the
  fork, into the original by default): the records go into the original's
  talk as any member's do, its revisions the fork's branch against the
  original's base as the site serves it, recorded by the author's app when
  the branch moves. The original's owner merges it as any other, the fork's
  branch fetched from the site as `refs/pull/<n>/head`.
- Not yet: sharing the original's stored data (David's choice of what
  happens to a fork when its original is deleted or rewritten), and forks of
  private repositories.

### Branch protection

- At least every rule GitHub's rulesets have: require a pull request,
  required approvals, dismiss stale approvals, code owners' review,
  approval of the last push, conversations resolved, required checks (and
  up to date with the base), required deployments, signed commits, linear
  history, the merge queue, no force-push, no deletion, restricted creation
  and updates, required workflows, file path, extension and size rules, and
  commit message rules; for branches and tags.
- Plus rules by folder: "`docs/` needs no approval, `core/` needs one from a
  code owner".
- Bypass only where a rule allows it, by role, as GitHub's bypass list: the
  list is part of the signed rule, so everyone sees who may bypass.
- Enforced twice:
  - Boxes check a push against the rules before taking it, and refuse it
    with GitHub's "protected branch" error.
  - Every reader (the app, every device, every box) checks again from the
    signed records, so a modified client only fools itself.
- Private repositories are encrypted, so boxes can check only what they
  see there (signatures, who signed); every reader's check holds for both.
- Required checks, and where they must have run: ci.md, Checks.

### Merge queue

A ruleset's "require merge queue" rule, set with a depth (1 to 16, how many
candidates are tested at once) and the checks each must pass. While it is on,
nothing else lands on the branch.

- A pull request is queued by someone with Write: a signed record holding the
  head queued. Anything pushed to it after takes it out, saying so on the
  pull request; only a person queues it again.
- A candidate is the merge commit of the base (or the candidate ahead) and
  the queued head, pushed to `queue/<number>`. Its jobs are raised as
  `merge_group`.
- When its required checks passed, the base moves to that very commit, so
  only a tree that was tested is merged. Every reader checks this from the
  records: the commit is git's clean merge of the base and a queued head,
  tree included, and a check of that commit passed. Anything else is judged as a push without the queue,
  and refused.
- A run that was cancelled, or never got a runner, is no result: the pull
  request waits. A failed check takes the front one out; one further back
  waits for its turn, since what is ahead of it may be the cause.
- A push of the base raises no job whose check already passed on that commit.
- Reviews, conversations and the other rules hold for the merge as for any.
  Not queued: a fork's pull request, and one that changes the workflow a
  required check comes from (its result could not be trusted). Both are
  merged by hand with the queue off.
- Any device may run a pass: the candidate branches are the only state.
  The app passes after a sync; `commonty queue <repo>` passes on demand.

The rules are `commonty_git_core::queue`, the device's part
`commonty_git::queue`.

Threats, each with its test (`core/git/core/tests/queue.rs`,
`app/git/src/e2e_queue.rs`):

- A push slips in after queueing: it takes the pull request out.
- A failed change lands with one behind it: nothing behind a failure merges.
- A queued pull request is merged by hand, untested: refused.
- A pull request brings a workflow that always passes: its runs do not count.
- Someone who can push replaces a candidate with a merge that carries more
  than was reviewed: a candidate counts only if its tree is exactly git's
  merge of its two parents.

### Programs

Scripts and agents use `commonty` (cli.md) as they use `gh`, through the
running app with Developer settings on. Every command prints the app's JSON
on standard output.

```
commonty pr list|view|create|comment|resolve|review|diff|edit|merge|queue|unqueue <repo> ...
commonty issue list|view|create|comment|edit <repo> ...
commonty queue <repo> [run | on --checks a,b [--depth n] | off]
commonty git checks <repo> <commit>
```

Merging, queueing and the queue's setting are asked in the app each time. A
failure exits 1 (3 while Git is off for programs, cli.md) and prints
`{"error":{"code","message"}}` on standard error;
the codes are `locked`, `denied`, `not_found`, `refused` (a rule) and
`failed`. Codes stay; messages may change.

A comment may be on a line of the change, or a reply in such a conversation.
Lists narrow by title, label and author. A diff is of one's own repository.

In the app a pull request's Files shows its change as a commit's page does,
all files or one alone (`/pull/<n>/files?file=`), and a line's number opens a
comment under it. A conversation stands under its line only on the revision it
was written on; one of an earlier revision, or of a line not shown, stands
below the file and names its line. A file with a viewer of its own
(`host.changed`) opens in it, before and after, as in a commit.

`concurrency` groups, of a workflow or of a job, work as on GitHub: one of a
group runs, one more waits and takes the place of any that waited before, and
`cancel-in-progress` stops the running one, the new one starting once its boxes
have stopped. A replaced run that had not started leaves no record. Groups are
kept by the device that queues the runs, so runs raised on two devices are not
grouped together. A job nothing can be sent to (no runner for it, an OIDC
token) holds no group, nor does one not yet let run; one that waits for
approval keeps its group. A run whose record on the device cannot be read is
not sent and says so on its repository's page; it holds nothing else.

#### Environments

An environment is a record of one repository, kept and signed like its secrets,
in the owner's private storage: a name, the branches that may deploy to it
(patterns; `refs/tags/...` for tags; none means the default branch only), and
whether the owner must approve each run. A secret may belong to an environment:
a job is given it only when it names that environment and passes its rules, and
it replaces a repository secret of the same name, as on GitHub. They are set in
the repository's CI settings in the app.

The device that sends the job decides, before anything leaves it
(`core/git/remote/src/environments.rs`):

- the run's ref, as that device worked it out, must match the environment's
  patterns, else the job fails, saying why, and nothing is sent;
- no pull request's run passes, the owner's own included;
- where approval is asked for, the job waits until the owner approves that run
  in the app, under Runs (no command and no program's key approves);
- it goes only to the owner's own hardware;
- a job naming an environment that has no record fails, rather than run as if
  it were guarded; one whose record cannot be read waits.

Both are filed under the repository's own id, not its name, so a rename or
making it public keeps them, by an older app too; a deleted repository loses
them. Without approval, anyone who may push to an allowed branch can use its
secrets.

`commonty git wait` waits instead of asking again and again. Without `--since`
it answers at once with `{"at":N,"changed":false}`; with `--since N` it
answers when something in Git or CI has changed since then, or after
`--seconds` (60; at most 600). Read the state after the first answer, then wait
on its `at`: nothing is missed between. It hears this computer's own pushes,
comments and reviews, and what the change feed brings (feed.md) once taken in.
It says that something changed, not what. A comment another member writes on a
public repository sends this account no signal, so it is heard only with the
next change or sync.

`commonty git rerun <repo> <commit>` runs the commit's workflows once more, on
the owner's device: for the branches and tags at it, and for open pull requests
with it as head (at the next pass over them). Jobs that passed on the commit
are not run again, unless others need them or `--all` is given; the new run's
checks replace the old one's. Refused while a run of the commit is going.

A workflow with `on: workflow_dispatch` is started by hand under Runs, or with
`commonty git run-workflow <repo> <workflow> [name=value ...] [--ref <branch or
tag>]`; `commonty git workflows <repo>` lists them with their inputs. The
workflow is read at that branch or tag (the default branch), and its inputs are
checked against it: unknown ones and missing required ones are refused. In
`inputs`, a boolean or a number is one; in `github.event.inputs`, text.

The default branch's `on: schedule` lines run while one of the owner's devices
has the app open and a copy of the repository: each looks after it syncs, and
the time of the last run is kept with the repository, so another device does
not run it again. A time that came due while no device was looking is run once,
late, however many were missed. A schedule seen for the first time starts from
then.
Two devices that look at the same moment name the run and its jobs the same
(from the repository, the workflow file, the cron line, the minute it came due
and a secret kept with the repository, so that nobody else can name it): the
controller takes each job once, and the other device drops its run.

Not yet: logs of a job, or one job's re-run alone, by these commands, and use
without the app unlocked.

#### Git over HTTP, on this computer

A key also answers the `commonty` command: with `COMMONTY_KEY=<id>:<secret>`
and `COMMONTY_ADDRESS` set, `commonty git` sends each request, framed as to
the app, to the same loopback address. It sends the secret nowhere else.
Beyond reading and pushing, a key holds only the rights it was given: issues
and pull requests (never approving, merging or the merge queue), releases,
packages, and workflows (pushing a change to `.commonty/workflows` or
`.github/workflows`: they run with the repository's secrets, so writing alone
does not reach them). A request no right names is refused: secrets, deleting, visibility,
another member's repositories.

A program that cannot go through `commonty` (a build server's own git, a tool
that wants a password) uses stock git at
`http://127.0.0.1:41732/<you>/<repo>.git`, with a limited key: its id is the
user name and its secret the password. Keys are made under Git, Keys, and on a
repository's settings for that repository alone, its deploy keys
(`core/git/keys`, `app/git` keys.rs, `app/web/screens/git/keys.js`). A key has a
name, its repositories, read or write, and an end date at most a year away, a
month if none is chosen. The secret is shown once; the list says when each key
was last used; a revoked key is refused from its next request. Settings,
Programs lists them with every other program's key.

- Loopback only, and only while the app is unlocked. No box serves it, so there
  is no push from another computer and none while the app is closed, and no box
  is ever given a key's secret.
- This computer checks the key and writes with its own device key, as for the
  `git` command: branch protection, the queue and CI apply as they do to it.
- A key names its repositories by the random id in each one's signed record,
  not by name. It follows a rename, and never reaches a later repository of the
  same name, whichever device deleted the first and made the second: every
  request looks up the id the name has now.
- A key has every branch of its repositories, and reads. Pushing is a
  choice; replacing history and deleting a branch are each one more. It makes no
  repository, and one push is at most 2 GiB.
- Git LFS does not go over this address yet.


### Limited keys: Git's side

One kind of key serves all of Commonty (limited-keys.md, `core/accounts/limited`,
built apart from this page). Its `Repository` service declares what a key can
name: a repository and branch patterns, and these actions. Git serves `fetch`,
`create-branch`, `push`, `force-push` and `delete-branch`, on this computer
alone (above). A key that writes through a box needs every reader to check it,
which is not built. Where each is then checked:

| action | checked |
| --- | --- |
| `fetch` | by whoever holds the repository's read key; a box never holds a private one |
| `create-branch`, `push`, `force-push`, `delete-branch` | by every reader, on the signed tip |
| `comment` (reviews that do not approve), `open-pull`, `edit` | by every reader, on the batch |
| `approve` | by every reader, on the batch; whose approval counts is still the ruleset's to say |
| `set-check` | by every reader, on the check record, which names its commit (the key limits only the branch) |
| `merge` (queueing included) | by every reader, on the tip and the queue record |

A box or the Worker is not trusted to hold a key to its limits. It may refuse
early what it can see is outside them, and every reader checks again from the
signed records, so a box that does not check gains nothing. A key never widens
its maker's rung, and never passes a ruleset its maker would not. Settings and
rulesets are no key's action.

### Notifications

- In the app: a bell, and phone and desktop pop-ups.
- Watching per repository as on GitHub: all activity, participating and
  mentions, ignore, or custom (releases only, and so on).
- Email optional for each kind, off by default.
- Made on the device from the signed records it syncs.
- Built (2026-12-08), in the app: the bell on Git's home with what is
  unread, the Notifications page (newest first, Mark all as read) and a
  Watch choice on each repository (all activity, participating and
  mentions, or ignore; the member's own repositories all by default,
  others' participating). A member hears of their own repositories, the
  threads they opened, commented in, reviewed or were asked to review or
  assigned to wherever they are, and @mentions of them as a word; never of
  what they did themselves. Others' repositories are looked in once the
  member wrote in them or watches them. Read up to a time kept on the device
  (`notify.json`). Not yet: phone and desktop pop-ups, custom watching
  (releases only and so on) and email.

### How the records are built

Picked while building (2026-12-07), for David to review.

- A batch is: a version byte, a flags byte, the author's account key only when
  the batch is not in the author's own space, the first 4 bytes of the
  signing device's key, the author's clock (a varint), the records, and one
  Ed25519 signature. The signature covers the repository's opaque id and the
  author too, so a batch counts in one repository only. Its id is the BLAKE3
  of its bytes; a record is named by the first 16 bytes of that and its place
  in the batch.
- Records: opening an issue or pull request, a comment, a line comment (or a
  reply in its conversation), a register write, a pull request's revision, a
  review, a merge. Numbers are varints and texts are a varint length and the
  bytes, so a comment on #4242 is 4 bytes and its text; the records of a batch
  are compressed together with zstd and a dictionary shared by all batches
  when that is smaller. A comment alone in a batch costs its text and 79
  bytes (`core/git/core/tests/collab.rs`).
- Everything that changes is a register: title, text, state, draft, lock, base
  branch, milestone, each label, assignee and requested reviewer, pinning,
  edits of a comment, hiding and deleting, resolving a conversation, each
  person's reactions, dismissing a review, auto-merge; and on the repository,
  label and milestone definitions, who may post, blocks and rulesets. The
  rule, once: a write names a number, one past the value its writer saw, and
  is judged at an index the writer does not pick, the access record change
  the users Worker stamped its batch with (its signature over the batch's
  records and the record's length then), or unstamped, the newest the
  reader holds. It counts when its author is allowed there and its number is
  1 or a counted write holds the number before it. The value is the counted
  write with the highest number, then the higher record. So writes that are
  not allowed change nothing (a ruleset never loses its rules to them), a
  demoted or removed author's later writes never count, anyone allowed can
  always move a value on, and numbers grow one a write, so nobody pins a
  value with a huge one. Merges and others' revisions are judged the same
  way. Other records count while their author's account lists the device
  and its rung allows it, in the newest access record the reader holds:
  - anyone who may post: open, comment, review, react, and edit, close or
    reopen their own issue or pull request;
  - Comment: titles, state, labels, assignees, milestones, review requests,
    locking, label and milestone definitions;
  - Write: revisions of someone else's pull request, merging, pinning,
    hiding, dismissing reviews, editing others' comments;
  - Manage: deleting others' things, who may post, blocks, rulesets.
- Who may post, locks, blocks and rates are checked when a record is taken
  in (box and app), not in the fold: what was taken stays, as on GitHub.
- A pull request holds others up as the one below them only when its branch
  is in the repository, is neither the default branch nor its own base, is
  covered by no ruleset, and its tip was written by its author (or they have
  Write): nobody stops another's merge by opening one "from" its base.
- Rules compare file paths and ref names as written and also folded (ASCII
  case, fullwidth and Cyrillic or Greek look-alikes, invisible characters,
  `.` segments, trailing dots and spaces, an NTFS `:stream`), whichever is
  stricter: `bin/X.EXE.` is an `.exe`, `Secrets/./key` is under `secrets/`,
  and a name only folding to an easier folder rule never gets it.
- A pull request's revisions are numbered as registers are (n counts while
  n - 1 does), by its author or someone with Write. Each carries the head
  and base commits and the change's patch id (`git patch-id --stable`), which
  approvals stick to.
- Numbers: the opening record carries 16 random bytes and the counter's
  signature over (repository id, number, BLAKE3 of the author and the record
  without its number and signature), so the counter sees a hash it can learn nothing
  from, and one ticket fits one record. Two different records with one
  number (a counter that signed twice) show as that, never as a thread.

### Where the records are kept

Picked while building (2026-12-07), for David to review.

- A repository gets an opaque id, 16 random bytes in its repository record
  (`CGM2`), made with its first issue or pull request and kept through
  renames. The counter knows it by this alone.
- The counter is in the users Worker: `POST /v1/git/number` takes the
  repository id, the hash of the opening record (without its number), the
  account and a device's signature at the Worker's time (5 minutes either
  way), and answers the next number and its ticket, the names key's
  signature. Numbers go one after another per id, from 1; each id's last is
  stored under `~g:<id>`, read when first asked. A member device of an
  account that may still write, at most 120 numbers an hour.
  `GET /v1/git/number/<id>` says the last given, so a reader can tell
  numbers it holds nothing of.
- Batches are files named by their id: in a private repository,
  `git/<repo>/talk/<id>` in the owner's storage; in a public one,
  `git/pub/<repo>/talk/<id>` in the owner's space on every box, or, written
  by another member, `git/talk/<owner>/<repo>/talk/<id>` in theirs, naming
  its writer. A batch's records decompress only to the size their frame
  declares, at most 1 MB.
- A box takes another member's batch for a public repository when its name is
  its hash, it is signed by a device of the account of the space it was found
  in and names that writer, and the repository lets them post: anyone, until
  the owner narrows it (narrowing to collaborators or people followed takes
  no one else's for now, failing closed), not blocked, not into a locked
  conversation, at most 50 batches of a writer looked at a pass (taken or
  not) and 20,000 kept. A writer's copy that does not check out is noted by
  writer and id, and looked at again only once their account changes; it
  never stands in the way of another's copy of the same bytes. It
  keeps what it took for good and serves, beside the API: 

  ```
  GET /api/v1/repos/<owner>/<repo>/talk            { rid, owner, batches: [id], writers: [key] }
  GET /api/v1/repos/<owner>/<repo>/talk/<id>       a batch's bytes
  GET /api/v1/repos/<owner>/<repo>/account/<key>   a writer's account chain
  ```

  Readers check every batch again against the writer's account and the
  counter's tickets against the names key, and fold what checks out.

### How protection is enforced

Built 2026-12-07 (`commonty_git::protect`), for David to review.

- A tip record carries, signed (`CGT2`), the pull request it merges, every
  ruleset write the pushing device held (each ruleset's current write), and
  the rules it passed over by bypass.
- The pushing device judges each ref's move by those rulesets, from the
  commits the push brings (`git log`, with `%G?` saying whether git trusts
  a signature here), the files changed since the old tip (for a new ref, since
  the default branch), CODEOWNERS on the base (`.commonty/`, `.github/`, the
  top or `docs/`), and for a merge the pull request's approvals, requests
  for changes, unresolved conversations and stack. A refused move answers
  git's `protected branch hook declined`, one line naming each rule.
- Every reader (a box serving a public repository, a device listing any of
  its own) takes a tip only if it passes the rulesets it names, which the
  reader must hold as written by someone with Manage, and names every rule
  it passed over. A box also requires a tip it first sees to name every
  ruleset write the box held before that pass, so a client that leaves
  rules out is refused by the boxes; a reader offline cannot tell that on
  its own (a ruleset write and a push have no order it can check).
- Required checks read CI's check records (ci.md, Checks), and the merge
  queue is below. Not yet: deployments; a rule needing them refuses, failing
  closed. Commit signatures count only when git
  on the machine trusts the key.

### Storing pushes

The intended approach, an engineering choice for the build (as OpenAI's
Pando stores git): each signed tip names the packs it came with and those
it depends on; packs are kept as received and merged into growing groups in
the background, never repacked.

## Order

1. Encrypted private repositories; a code browser for the owner; public
   repositories anyone can browse and clone.
2. Accounts and sign-in (accounts.md), and sharing.
3. Issues and pull requests (Collaboration).
4. CI (ci.md).

## Decided

Defaults picked while building step 1 (2026-12-05), for David to review.

- The remote's address is `commonty://<owner>/<repo>` (`commonty::<owner>/<repo>`
  works too). It is for the owner's own repositories, private or public, read
  and write. Anyone's public repository is cloned over HTTPS:
  `https://git.commonty.org/<owner>/<repo>.git`, no account.
- Names: a repository is 1 to 100 of `A-Z a-z 0-9 . _ -`, starting with a
  letter or digit, no `..`, not ending in `.git` in any case. As on GitHub
  (David, 2026-12-07): shown as typed (`MyApp`), unique per owner without
  case (`myapp` cannot be made beside it), and a name in any case finds it,
  the page moving to the address in its owner's case. Everything of a
  repository is kept under its name lowercased (storage, the device's copy,
  the box's folder); its record holds the name as typed, and renaming to a
  new case changes only that. Names made before were lowercase and keep
  working as they were. `proofs/model/Git/Names.lean`: no two of an
  owner's repositories fold to one name, and any case finds the one held.
  Only branches (`refs/heads/`) and tags (`refs/tags/`) are kept,
  with git's own ref rules and no `@ " < > | \``.
- A repository is packs and signed records, never a file rewritten. Packs come
  from `git pack-objects` (whole, never thin) and go in with `git
  index-pack`: git is never reimplemented. Each push adds one tip record per
  ref: owner, repository, ref, a sequence number, the record it follows,
  the commit, whether it was forced, signed by one of the owner's devices
  (the account chain says which). A record counts only while the account
  lists its signer.
- The tip of a branch is its record with the highest sequence number, the
  higher record id on a tie. Every device and box folds the records it holds
  the same way, so they agree whatever order records came in, and holding
  more records never gives an older tip (proved, `proofs/model/Git`).
- A push to a branch that moved since the device last saw it is refused as
  git refuses it ("fetch first", "non-fast-forward"); git compares against
  what the helper lists, and the helper checks again against the records just
  before it writes.
- Force-push is `git push --force` (or `+ref`): the record says it was
  forced, and is signed like any other.
- Two devices pushing to one branch while apart: both pushes are kept. One
  becomes the branch (the rule above), the other is shown beside it as
  `<branch>-conflict-<8 hex>` (as storage keeps both versions of a file). A
  later push that contains the conflict's commits settles it, and so does
  deleting the conflict branch or a force-push.
- Rollback: a device keeps, per remote, every record that checked out and
  the tip it last saw of each ref, and folds what it kept with what the
  boxes answer, so a record a box withholds moves it nowhere; with its copies
  gone too, it refuses an older answer than it saw. A box keeps every record
  it ever checked and folds those, so a record taken away or an older one
  put back changes nothing it serves. A box that missed
  a push serves the older tip until a device of the owner's looks at the
  repository again and carries the push over (Writing in the clear).
- Going public: `commonty git public <repo>` copies its packs and records,
  unencrypted, into `git/pub/<repo>/` in the owner's space on every box the
  device reaches, with a newer repository record saying public. Going back:
  `commonty git private <repo>` writes it into storage again, encrypted,
  leaves a newer record saying private on the boxes (they stop serving it at
  once), and deletes the public copy from every box it reaches. Then it
  purges it (Purging the public copy). A clone someone already made cannot
  be taken back.
- Large files: a file over 100 MB is refused at push, naming it (GitHub
  refuses there too); larger files go in Git LFS (Large files). A
  public pack is kept in parts of 16 MB, one box request each.
- Offline browsing: a private repository is browsed from the device's own
  copy (the app keeps one per repository it opened), so it works offline; a
  push while offline is saved on the device and uploaded at the next sync,
  as storage does. Public repositories are browsed online, or from a clone.
- Importing with full history: `git clone --bare <url>`, then `git push
  --mirror commonty://<me>/<repo>` from it. Refs other than branches and
  tags are refused by name. Mirroring to GitHub: later.
- Owner names: the owner part of an address is a username. A box serves a
  public repository under a username only when the names log says that
  username's account has that owner's storage name, its first root (which
  stays when the recovery key is replaced, storage.md), and the box holds a
  valid chain for it. The app knows its account's username; a `commonty://`
  address naming an accessible organisation resolves its signed access record
  and the repository's own content namespace. The helper carries that explicit
  owner through IPC; changing the app's selected space never changes where a
  clone or push goes. Each borrow checks the current account, device and
  repository rung. Unrelated owners still require their public HTTPS URL.
- Public repositories are full copies on every box the device reaches; they
  are not erasure-coded (the ratio question goes away for them).
- Raw files are served with `Content-Security-Policy: sandbox` and as plain
  text or a download, never as a page, so a repository cannot run script on
  git.commonty.org. A separate origin for raw files is later.
- Search: boxes index public repositories from public data only. Code is
  indexed at the default branch's tip, files up to 384 KB, text only, at
  most 50,000 files and 100 MB of text per repository. Private repositories
  are searched on the owner's device, in the app, by the same library.

Picked while building the pages (2026-12-05), for David to review:

- One set of screens for the app and the site; the site leaves out New
  repository and Settings, and offers only the HTTPS clone address. In the
  app, the `commonty://` address is shown for the member's own repositories
  only, and HTTPS beside it once a repository is public.
- The window's `git` command checks every action at the window's edge
  (`app/core/src/git.rs`: only the actions the pages send, every repository
  name, ref, path and site read in them) before `commonty_git::app` takes
  it. The list and a repository's card sync the device with the boxes first,
  so a push from another device or the terminal shows when they open.
- Other members' public repositories are read from the site by the app, not
  the window, while the app is unlocked, without holding the device.
- A README is drawn by the kit's own Markdown reader: elements made one by
  one with their text as text. HTML in it is dropped (its tags removed, the
  words between kept). Links to other files of the repository stay in the
  pages; links to the web are links on the site and plain text in the app
  (the window never opens an address); `javascript:` and every other scheme
  are text. Images show as their alt text.
- Code and diffs are text, never markup; the code's colours are by line as
  the design has them (comments green, lines opening with a keyword blue).
- Search filters are one owner and one language at a time, sent as `owner:`
  and `lang:` words. The Commits tab's search filters the commits shown (the
  API has no commit search). "Raw" is the raw address on the site, and in the
  app the file's text without line numbers.
- New branch asks a name and the branch it starts from. A branch is deleted
  after a Keep or Delete in its row, never the default branch. A repository
  is deleted only once its full name is typed.
- The Code tab's rows get their last commits from `last` after the folder
  shows, so a folder opens at once.

## API

What the pages use. Public pages call the box's HTTP API; the app calls the
same operations over its own repositories (private ones included) through
one window command, `git`, and gets the same shapes. JSON, camelCase. Times
are seconds since 1970. Object ids are hex. A ref may be a branch, a tag or a
commit id; it defaults to the default branch. Paths have no leading `/`.

HTTP (`https://git.commonty.org`), read-only, no sign-in, no cookies:

```
GET /<owner>/<repo>.git/info/refs?service=git-upload-pack   clone and fetch (smart HTTP, v0-v2)
POST /<owner>/<repo>.git/git-upload-pack
POST /<owner>/<repo>.git/info/lfs/objects/batch          Git LFS batch API, download only
GET /<owner>/<repo>.git/info/lfs/objects/<oid>           a Git LFS object's bytes
GET /api/v1/repos/<owner>/<repo>                         Repo
GET /api/v1/repos/<owner>/<repo>/branches                [RefInfo]
GET /api/v1/repos/<owner>/<repo>/tags                    [RefInfo]
GET /api/v1/repos/<owner>/<repo>/tree?ref=&path=         Tree
GET /api/v1/repos/<owner>/<repo>/blob?ref=&path=         Blob
GET /api/v1/repos/<owner>/<repo>/raw?ref=&path=          the file's bytes
GET /api/v1/repos/<owner>/<repo>/readme?ref=             Blob, or 404
GET /api/v1/repos/<owner>/<repo>/commits?ref=&path=&limit=&after=   CommitList
GET /api/v1/repos/<owner>/<repo>/commit/<id>             CommitDiff
GET /api/v1/users/<owner>/repos                          [Repo]
GET /api/v1/search/repos?q=&page=                        RepoHits
GET /api/v1/search/code?q=&page=&owner=&repo=            CodeHits
```

Errors are `{"error": "<plain words>"}` with 400, 404 or 500. Lists of
commits are paged by `after` (the last id shown) and `limit` (default 30, at
most 100); searches by `page` (from 1, 20 hits a page).

Shapes:

```
Repo       { owner, name, description, topics: [str], defaultBranch, public: bool,
             updated, branches: n, tags: n, cloneUrl, conflicts: [str] }
RefInfo    { name, commit: CommitSummary, conflictOf: str|null }
Person     { name, email, time }
CommitSummary { id, summary, author: Person, committer: Person, parents: [id] }
Commit     CommitSummary + { message }
CommitList { commits: [CommitSummary], next: id|null }
TreeEntry  { name, path, kind: "dir"|"file"|"link"|"submodule", mode, id, size: n|null }
Tree       { ref, commit, path, entries: [TreeEntry] }     dirs first, then by name
Blob       { ref, commit, path, id, size, binary: bool, truncated: bool,
             text: str|null, language: str|null }          text up to 1 MB
FileDiff   { path, oldPath: str|null, status: "added"|"modified"|"deleted"|"renamed",
             additions, deletions, binary: bool, truncated: bool, hunks: [Hunk] }
Hunk       { header, lines: [{ kind: "context"|"add"|"del", old: n|null, new: n|null, text }] }
CommitDiff { commit: Commit, files: [FileDiff], truncated: bool }   at most 300 files, 3,000 lines each
RepoHits   { total, page, hits: [Repo + { score }] }
CodeHits   { total, page, hits: [{ owner, repo, path, ref, score,
             lines: [{ number, text, ranges: [[start, end]] }] }] }
```

Search queries are words; `"quoted phrases"`; `owner:`, `repo:`, `path:`,
`lang:` and `topic:` narrow them. Repositories rank by name, then topics and
description, then owner, weighted by how recently they changed; code by
matches in paths and file names first, then in text, rarer words counting
more.

The app's command `git` takes `{ "do": ... }`, and answers with the shapes
above; private repositories come from the device's own copies:

```
{ do: "repos" }                                   [Repo]   the member's own, private and public
{ do: "repo", repo }                              Repo
{ do: "branches", repo } / { do: "tags", repo }   [RefInfo]
{ do: "tree", repo, ref?, path? }                 Tree
{ do: "blob", repo, ref?, path }                  Blob
{ do: "commits", repo, ref?, path?, limit?, after? }   CommitList
{ do: "commit", repo, id }                        CommitDiff
{ do: "readme", repo, ref? }                      Blob | null
{ do: "search", q, page? }                        RepoHits    own repositories
{ do: "searchCode", q, page?, repo? }             CodeHits    own repositories, private included
{ do: "describe", repo, description?, topics?, defaultBranch? }   Repo
{ do: "visibility", repo, public: bool }          Repo
```

`repo` here is the repository's name (the owner is the member). Other
members' public repositories the app shows from the HTTP API.

What the pages need besides (added 2026-12-05 with the pages):

```
Repo       + { language: str|null, commits: n }   the default branch's main language
                                                  (by bytes) and its number of commits
RepoHits / CodeHits  + { facets: { owners: { name: n }, languages: { name: n } } }
                                                  counts over all hits, not one page
GET /api/v1/search/repos?q=                       an empty q lists every public
                                                  repository, most recently changed first
GET /api/v1/repos/<owner>/<repo>/last?ref=&path=  { "<entry name>": CommitSummary }
                                                  the last commit to touch each entry of
                                                  the tree at path (the Code tab's rows)
GET /api/v1/repos/<owner>/<repo>/paths?ref=       [path]   every file, for "Go to file"
```

and in the app's command:

```
{ do: "last", repo, ref?, path? }                 as /last
{ do: "paths", repo, ref? }                       as /paths
{ do: "create", repo, description, public }       Repo     an empty repository
{ do: "rename", repo, to }                        Repo
{ do: "delete", repo }                            null     every copy the device reaches
{ do: "newBranch", repo, name, from }             RefInfo  from: a ref
{ do: "deleteBranch", repo, name }                null     never the default branch
{ do: "public", path, query }                     JSON     a GET of /api/v1/<path> on the
                                                  site, made by the app for the page
```

`public` is how the app shows other members' public repositories: the window
talks only to the app, and the app reads the site for it. `path` must be one
of the GETs above.

The app reads and writes the rule sets by name (`rulesets`, `rulesetSave`,
`rulesetDelete`), every rule a record can hold; a set that a reader would not
read back is refused. A key and a program on this computer cannot.

## Pages

A repository's front page has its branch, clone addresses and commands, latest
commit with its checks, files and README, and beside them the description,
topics, licence, releases, languages (code only, by size) and contributors (one
per author address), counted from the copy on the device. The count is kept
beside the copy under the commit it was counted at: the page shows the kept one
at once, and a new commit is counted behind it from the commits since, or anew
after a rewrite. Past 200,000 commits the page says how many it counted. The
checks are what stands of the commit's runs: the newest attempt of each job.

Activity is a repository's year: a square a day for its commits, the months in
words under them, the issues and pull requests opened, and who wrote it. The
days are counted with the contributors, in UTC by the author's clock, a merge
for none. One's own profile adds up every repository of the account whose copy
is on this device, private ones too, and says how many are elsewhere; nothing
is fetched for it, and no one else sees it. For another member's public
repository the days come with the site's contributors, once its boxes say them.

A repository's settings are a section each, listed beside them: General (name,
description, topics, default branch), Access (who can see it), Branch and tag
rules (the sets by name, one open at a time, saved whole), Actions, Deploy
keys and Danger zone. A change is saved where it is made and says so there.

Under the header every page has the same row: Back, Repositories, Profile,
Notifications, Keys and Jump to (Ctrl+K), which finds a page, a repository or a
file. Back goes where one came from, with the scroll place and the typed filter
(`trail.js`). A repository's tabs show how many issues and pull requests are
open.

Every kind of page is reached from Git's first page, and each has a link to its
parent; `tests/ui/crawl.js` walks the screens with made-up data and fails
when one does not.

The pages are one set of screens (`app/web/screens/git/`), drawn in the app
from the `git` command and on `git.commonty.org` from the HTTP API. The kit
pieces they add (repository header, file tree, code with line numbers, diff,
Markdown) are in `app/web/kit/` for any service.

The site: every GET that is not `/api/`, `/_/` or a `.git` address answers
the page (`app/site/git.html`), which draws the screen its address names:

```
/                                   public repositories, newest first
/search?q=&type=repos|code          search
/<owner>                            a member's public repositories
/<owner>/<repo>                     Code: the default branch
/<owner>/<repo>/tree/<path>?ref=    a folder        /<owner>/<repo>/blob/<path>?ref=   a file
/<owner>/<repo>/commits?ref=&path=  history         /<owner>/<repo>/commit/<id>        one commit
/<owner>/<repo>/branches            branches
```

In the app every tab switches at once: each read is drawn from what was
read before and read again behind it, the page drawn again in place if the
answer changed; opening a repository reads its other tabs behind the one
shown. The app's reads answer from its copy of the repository with no call
to storage; only a fresh look (`refresh`, storage synced and the copy
brought up to date) waits on the boxes, and the window asks for it behind
what it shows, at most every 30 seconds a repository. A new repository
shows at once as saving while its records reach the boxes; a refusal (the
users service did not answer, say) takes it away and says why.

Git's home draws the member's list from the copy of it kept on the device
(`cards.json` beside the copies, rewritten by every fresh look), with no
storage, box or network. Listing every box and the repository record on
each one would keep it waiting, while a fresh look held the device's state for 3 to 5 s and every
other call (the members' column, the bell, each tab) queued behind it. A
call now borrows the device's client and holds nothing else while it waits
on the boxes, and the site's reads wait for no client at all. The UI walk
times Git's home after a restart with no network and with a slow one.

A device that has no copy of a repository yet shows its page before the
copy is whole (`early.rs`). The start of a pack, cut after any object, is a
pack of its own, so what is looked at first is written first: the commits,
the newest commit's folders, its README and small files (256 KB), older
folders, then the large files and the older ones. The first mirror takes in
the small packs, then cuts the others as they come, at 1 MiB and twice as
far each time, into `kept/<repo>/first.git`. The page's reads wait for the
first cut that can answer them, and what none can answer yet (a large file,
the search) waits for the copy. A folder is drawn before who changed each
entry last is known, and Go to file finds the paths known so far, says that
more are coming, and asks again. A pack pushed before 2026-12-26 is in
git's own order, a folder's list beside its files: there the front page is
as quick, and the other folders fill in as the copy comes. Nothing but these reads ever sees the cuts, and they go once the
copy is whole. git names an object by its hash, and the branches' tips are
signed, so a cut needs no check of its own. No count of commits is shown
while some are missing. The list of repositories is drawn from their records
alone on such a device, and no longer waits for every copy. Measured
2026-12-25 with one push of 300 MB on a line of 50 Mbit/s with 40 ms round
trips (`first_opening_of_300_mb`): the list went from 56.2 s to 0.2 s, the
page with its README from 56.2 s to 0.8 s; the whole copy takes as long as
before (56.6 s). The same in 75 pushes: the list 1.0 s, the page 3.0 s.
Measured 2026-12-26 on the same line with 300 MB, 5,000 commits and 1,633
files, 131 of them large models (`what_is_there_at_1_5_and_20_seconds`):
every folder and all paths after 0.9 s (57.8 s before), a file of code after
1.4 s, a folder's history after 2.5 s, the whole copy after 60 s. Pushed in
the older order, Go to file finds 552 of the paths after 0.7 s and the rest
with the copy.

A repository opens the same way, cold too (`Local::quick`): its card is
kept beside its copy (`kept/<repo>/card.json`, written by every mirror),
and the page's reads (the card, tree, README, history, branches, a file)
answer from the copy's own packs with no storage, no box and no wait for
the client. The fresh look of the list mirrors every repository this
device has a copy of, and lists the others from their records at once;
their first copies are made behind it, one after another
(`copies_behind`), so one never opened has its files on the device too.
The window's fresh look of the repository brings it up to date behind the
page. A push this
process made or was told of leaves the repository to the usual reads
until it is mirrored again. Measured 2026-12-10 in the walk's world with
every box request taking 800 ms: before, opening a repository after a
restart waited for the list's fresh look to give back the client (over
30 s; on its own a mirror took 3.2 s private and 11.2 s public, nearly
all of it reading the records one by one); now its files are drawn in
under 100 ms, the UI walk failing above that (GitRepoColdOpen,
GitRepoColdNew, GitRepoColdSlow). A mirror keeps its card in memory under
the lock those reads take and writes it to the disk after letting go: a
flushed write held under the lock made a cold open wait on the list's
fresh look of other repositories (111 ms on a CI runner, 2026-12-17). A
mirror reads records it kept before
from the device, asks the boxes side by side (their lists, records and
pack parts, four packs at a time), and takes 1.6 s private and 4 s
public at that latency. Reads drawn again for an answer that changed
never read again (only opening a page does, or a push made stale), so no
answer that changes each time can make the page read in a loop.

In the app only (the site has no reader of collaboration records yet):

```
/<owner>/<repo>/issues?state=closed   issues, open or closed     /<owner>/<repo>/issues/<n>   one issue
/<owner>/<repo>/pulls?state=closed    pull requests              /<owner>/<repo>/pull/<n>     one pull request
/<owner>/<repo>/issues/new            a new issue                /<owner>/<repo>/pulls/new?head=   a new pull request
```

A pull request's page shows its conversation with revisions, reviews and the
merge in time order, its checks (ci.md, Checks), its stack, and to the
owner what merging needs as branch protection judges it, with merge, squash
or rebase. Opening one and merging need git beside the app; a phone opens
issues, comments and reviews.

`/_/` serves the page's files (`packages.git-site`: the kit, the fonts, the git
screens and `site/`); a username never has `_`. The page is sent with
`Content-Security-Policy: default-src 'self'; script-src 'self'; style-src
'self'; img-src 'self' data:; connect-src 'self'; object-src 'none';
base-uri 'none'; form-action 'none'; frame-ancestors 'none'`, and
`Referrer-Policy: no-referrer`. It loads nothing from anywhere else, has no
cookies and no sign-in, and offers only the HTTPS clone address.

## Built and not yet

Built (`core/git/`):

- `commonty-git-core`: the pure rules (repository, ref and topic names; the
  fold of tip records, conflicts, the next number, never going back),
  property-tested and modelled in Lean (`proofs/model/Git`). Collaboration's
  too: the records' bytes and their fold (`collab.rs`), every ruleset rule and
  the check of a push against them with bypasses (`protect.rs`), and stacks
  (`stack.rs`), modelled in `proofs/model/Git/Collab.lean`.
- `commonty-git` (`core/git/remote`): `git-remote-commonty` and
  `git-lfs-commonty` (git-lfs's transfer agent, Large files) as the app's
  clients, and the app's side (`serve.rs`): the signed tip and repository
  records, a repository kept by storage (private) or written to every box
  (public), going public and back, the 100 MB limit. `commonty git` (`list`,
  `public`, `private`, `describe`, `delete`) is the member's `commonty`
  command (agent.md). The file-key `commonty-git` is gone;
  `core/git/testing` answers the tests for devices whose keys are in files,
  never in a member's build.
  A public push, going public and a public description need the users
  Worker's current record of the repository to say public and be the
  device's newest (Writing in the clear), so a device that missed the
  repository going private writes nothing in the clear and one box away
  stops nothing; a box that was away is caught up at the next look. Reads from boxes are checked against the hashes the
  names carry, and a box's bytes that do not match are passed over.
- `commonty-git-view`: trees, files, history, diffs and README in the API's
  shapes, read with gitoxide, and the search library (repositories and code,
  ranked) the box and the app share. A commit is shown by its id only if a
  branch or tag reaches it.
- `commonty-git-box` (`os/services/git`): the box's service, on 127.0.0.1:
  every record checked against the owner's account and kept, the refs set to
  the signed tips, packs taken in by git, git http-backend for cloning,
  the API and search, `last` and `paths`, Git LFS's batch API for the
  objects served pointers name, and the site's page and files when
  `commonty.git.site` names them. A username is served only for the owner the names log
  gives it; a record naming someone else's username takes nothing of theirs
  down. What no served tip reaches is pruned. On when fleet.json has
  `gitUrl` and `usersUrl`, as it does: git.commonty.org answers from it.
- The pages (Pages above), in the app (Git on Home, the window's `git`
  command calling `commonty_git::app`) and on the site (`packages.git-site`,
  the box's `commonty.git.site` by default): the member's repositories,
  members' public ones, search, a member, New repository, a repository's
  Code, files, Commits, a commit's diff, Branches and Settings. The kit gained
  a repository header, a file tree, code, a diff and a Markdown reader.
- Tests: the rules' property tests; stock git end to end on two devices
  (push, clone, refused push, force-push, pushes made apart, going public and
  back, a stale device writing nothing in the clear, a rollback refused, the
  file limit); stock git-lfs end to end (`core/git/box/tests/lfs.rs`: a
  101 MB object pushed privately and cloned on the other device, a pointer
  without its object refused, going public, an anonymous HTTP clone with
  plain git-lfs, a box's made-up parts refused by hash on the device and by
  the box, going private again); the boxes holding ciphertext only for a
  private repository; a box serving signed tips only (one taken away, an
  unsigned one, another owner's claim to the name, a force-push dropping a
  commit, going private); the API and search; `git-vm`, a public clone over
  HTTP from another machine, a Git LFS file in it included; the app's
  end-to-end git test (made in the app, pushed to by stock git, read back)
  and its walk through every Git screen on that repository; `git-site`, the
  site's page for an anonymous visitor in Chromium, and the Markdown reader
  against hostile input.

- Issues and pull requests (Collaboration): the records, the counter, their
  storage and the app's screens (Pages), with a pull request's changed files,
  comments on lines, forks and the notifications page.

Not yet, beside GitHub and Forgejo, in the order they are built, each its own
small change. "App" is an app release; a box or Worker release is named where
one is needed.

### 1. Working together in a private repository

- There: organisations and what each person may do in them (accounts.md,
  Access), "One thing" to give out a single repository, and an organisation's
  repositories in the app and with stock git (`app/git/src/shared.rs`): list,
  read, make, branch, push, fetch, large files and releases, each checked
  against the space's access record.
- Missing: the owner at New; an organisation's repositories in Git's list
  while one's own space is open; moving a repository of one's own into an
  organisation; and issues and pull requests, whose records are read there as
  the owner's alone, so no member's would count.
- A person sees: New asks who owns it, themselves or an organisation they may
  write in. Git's list has both, each with its owner. Settings has "Move to an
  organisation", which says who can read it from then on. Code, issues, pull
  requests and reviews are as on one's own, each under its writer's name.
- Stands on: shared spaces (shared-content.md) and the access ladder.
  Nothing of Git's own.
- Release: app. A private one needs nothing of the boxes, which hold sealed
  bytes and take a write by its ticket. A public one of an organisation needs
  boxes that judge a push by the access record (`core/git/box/src/access.rs`).
- Proved by: two people on two devices, one with Write and one with Read:
  clone, push, issue, pull request, review and merge with stock git and in the
  app; the reader's push refused; a person taken out reads nothing new. A move
  stopped at each step leaves one whole repository. The walk makes one in an
  organisation and opens it from the list.

### 2. Notifications

- There: the bell and its page, made on the device from signed records; three
  choices a repository (Notifications); on Android, the wake, the notify-only
  key and sealed previews that Mail and Photos use (feed.md).
- Missing: a pop-up for Git on the phone and any pop-up on a computer; finer
  choices; one thread followed or muted; the same choices on every device
  (they are in a file of one device).
- A person sees: on a repository's Watch, all activity, participating and
  mentions, nothing, or custom with a switch each for issues, pull requests,
  releases, pushes and failed runs. On an issue or pull request, Follow or
  Mute. In Git's settings, for each kind, only in the bell or also as a
  pop-up. A press opens the conversation.
- Stands on: `core/feed/src/notify.rs`, `app/device/src/notify.rs` and
  Android's `Push.kt`, extended where Git needs a kind they lack; the choices
  are kept in the member's own storage. Computers have no shared pop-up yet:
  it is made once, for every app.
- Release: app. A locked phone names a private thread only with a sealed note
  written beside the change; for another member's public repository it is
  woken only by boxes that wake its followers, which is a box release.
- Proved by: each choice against each kind of event; a choice made on one
  device read on another; what one did oneself never told; a press opening
  the thread in the walk, and on an Android emulator.

### 3. Changing files

- There: branches made and deleted in the app, pull requests opened and
  merged, pushes checked against the branch's rules.
- Missing: any change to a file.
- A person sees: Edit on a file; New file and Upload on a folder; Delete. Then
  a message, and either a commit on the branch or a new branch with a pull
  request, the only choice where the rules ask for one. If the branch moved
  meanwhile, both versions are shown and nothing typed is lost.
- Stands on: the push the app already makes (`serve.rs`), and the editor and
  previews other apps use.
- Release: app.
- Proved by: the commit read back by stock git with the right parent, author,
  mode and unchanged other files; a rule that refuses it; a branch moved
  between opening and saving; a file of Git LFS kept as one; the walk.

### 4. Everything without git installed

- There: trees, history, diffs, search and the first copy read with gitoxide.
- Missing: packs made and joined, ancestry, merges in their three ways, and
  the copy's upkeep call the git command (`gitcli.rs`, `collabapp.rs`,
  `actions.rs`, `app.rs`). Windows needs git beside the app, and a phone only
  reads.
- A person sees: no difference on a computer without git, and on the phone
  opening, reviewing and merging pull requests and changing files. Stock git
  in a terminal still needs git.
- Stands on: gitoxide, which the app has. A part of it that is not built in
  today counts as a new library and is asked for first.
- Release: app.
- Proved by: every end-to-end test run a second time with no git in the path;
  each merge's tree the same as git's over many made-up histories, conflicts
  and renames included; on Windows in CI and on an Android emulator.

### 5. A copy kept on GitHub

- There: nothing in the app.
- Missing: all of it.
- A person sees: in a repository's settings, the GitHub repository, a token
  typed once, when it was last sent and what failed. Branches and tags are
  sent after each push, forward only: a branch that moved on GitHub is left
  and said, never overwritten.
- Stands on: a token sealed to the device, as programs' keys are, never in an
  address or a log. The device that has it sends; the boxes never see it.
- Release: app.
- Proved by: a stand-in GitHub: sent, refused, moved there, limited, and the
  app locked halfway.

### 6. Bringing one from elsewhere

- There: a push of everything into an empty repository, with stock git.
- Missing: the words for it, and issues, pull requests, comments and releases.
- A person sees: on an empty repository's page, "Bring one from elsewhere"
  with the few commands to copy. The conversations come with a typed command,
  which run again brings what is new.
- Stands on: the same records as everyone's, each saying who wrote it on
  GitHub and when.
- Release: app.
- Proved by: the page's own commands run on a made-up repository, its branches
  and tags compared; the typed command against a stand-in GitHub, stopped at
  each step and run again with nothing twice.

### Small ones

- The merge queue's screen: it is set and watched with `commonty` (Programs).
  App.
- Git LFS file locking (`git lfs lock`): not served. App for a private
  repository; a box release for git-lfs over HTTP.

### Known limits

- Boxes never tell each other of a push: a box that missed one serves the
  older tip until a device of the owner's looks at the repository again.
- A packed history in a public repository's old packs stays on the boxes'
  stores after a force-push (the box serves none of it): a leaked secret must
  be rotated, as on GitHub.
- Organisations' and shared repositories: the box's check of a push against
  the access ladder is built (`core/git/box/src/access.rs`, with Git's own
  rules in `commonty_git_core::rules`: branch protection and per-folder
  write rules go there and only narrow a rung); no public repository is
  owned by an organisation yet. Private ones are: whoever has Write on Git
  in an organisation picks it as Owner on the New page, its repositories
  are listed beside one's own, and each page works in the space its address
  names, whichever is picked in the header. Their issues and pull requests
  are kept in the space as its files are: each batch is signed by its
  writer's device and judged by the rung the writer held when it was
  written, so what someone wrote stays after they leave. That time is the
  writer's own word, and whoever has Write can change any file of the space: its
  members with Write trust each other. Writing an issue is writing to the
  space, so it takes Write; those with Read or Comment read them. A merge
  and its record go out as one change; a change that comes second to
  another member's is made again on theirs. The bell counts every
  organisation's repositories with one's own; unless a member says
  otherwise they hear there of what they take part in, not of everything.
  A star there is a record in the space, so it takes Write, and the
  repository joins the member's own list of stars, which stays in their own
  storage. Branch rules there, and moving a repository into an
  organisation: next.

## A GitHub project's needs

What the Commonty repository uses on GitHub, held against Commonty Git and CI.
It is a list of gaps, not a plan to move: nothing of the repository is copied.
Every test uses made-up repositories. "Works" means the named test passes;
none of them ran a job on a box.

| used on GitHub | here | proven by, or what is missing |
| --- | --- | --- |
| A repository of 2,600 files, 48 MB, 1,700 commits, many branches and tags | works | `a_repository_the_size_of_a_large_project_goes_across_whole` (`core/git/testing`) |
| Branch rules and required checks | works | `core/git/core/tests/protect.rs`, `check_records_from_assigned_runs` |
| Protected tags | works | rulesets take tags: `what_a_ruleset_covers` |
| Merge queue (`queue.yml`, `queue.py`, the `queue` label) | works, built in | `a_queued_pull_request_lands_only_as_the_commit_that_was_tested`, `core/git/core/tests/queue.rs` |
| `push` with branch, tag and path filters; `merge_group` | works | `core/git/remote/src/dispatch.rs` tests, `app/git/src/e2e_queue.rs` |
| `pull_request`, opened and updated | works | `an_open_pull_requests_workflows_are_queued` |
| `pull_request` with `types: [labeled]` | missing | no label event is raised (the queue does not need it) |
| `schedule` (app, release, queue, password clients) | works, while one of your devices has the app open | `a_schedule_runs_once_whichever_device_looks` |
| `workflow_dispatch` of a workflow, with inputs | works | `a_workflow_is_started_by_hand_with_its_inputs` |
| Jobs on `ubuntu-24.04` | partly | your boxes, or others for a public job with no secret; only the slim image is on any box, not the full one |
| Jobs on Windows | partly | `windows-lean` on your boxes; not tried with these workflows |
| Jobs on macOS | missing | no runner; the job is held |
| `needs`, `if`, matrix, `fail-fast`, `max-parallel`, outputs | works | `core/ci/workflow/src/graph.rs` tests, `one_job_one_leg_with_needs_filled_in` |
| `concurrency` and `cancel-in-progress` | missing | ignored: an older run goes on |
| Stopping a run by hand (`stop.py`) | missing | no command |
| Re-running | works, a commit's workflows | `a_commit_runs_again_what_did_not_pass_or_all_of_it`; not one job alone |
| Third-party actions, pinned by commit | works | `actions_imported_and_pinned` |
| The repository's own composite actions (`./.github/actions/`) | unknown | the engine takes the path (`unpinned_or_expression_actions_do_not_resolve_implicitly`); no job was run |
| Artifacts between a run's jobs | works | `what_a_job_uploaded_goes_to_the_jobs_after_it_until_the_run_ends` |
| Build caches | works in storage | `releases_and_caches_in_storage` |
| Repository secrets, held to branches and workflows | works, your boxes | `secrets_stay_the_owners_and_follow_their_repository`, `a_secret_is_held_to_its_branches_and_workflows` |
| Environments (`release`) and their secrets | missing | such a job is not sent |
| A token in the job (`GITHUB_TOKEN`, `QUEUE_TOKEN`) and `permissions` | missing | a job reaches no Git or CI command; OIDC jobs are not sent either |
| Releases with notes and files | works | `releases_and_caches_in_storage`, `core/git/box/tests/releases.rs` |
| Release files and artifacts up to 20 GB | unknown | the code sets no cap; never tried at that size |
| Build attestations (`attest-build-provenance`) | missing | a check says which box ran a job, not what a file was built from |
| Pull requests, issues and reviews by programs (`gh pr`, `gh issue`) | works on your computer | `commonty pr` and `issue`; `app/git/src/e2e_queue.rs` |
| Stock git from a program with its own password | missing | the `git` command works for your own programs only; no password of a program's own |
| Waiting for checks | works | `a_waiting_program_is_woken_by_a_push` |
| GitHub's HTTP API in scripts: runs and jobs (`gate.py`, `proven.py`, `full-image.py`, `core/cli` releases) | missing | `commonty git runs` and `checks` give some of it, on your computer only |
| GitHub's HTTP API: check runs, statuses, dispatches, labels (`queue.py`), issues (`holds.py`), caches (`cache.py`) | missing | `queue.py` is replaced by the built-in queue; the rest would be rewritten |

In the order they block: environments and tokens,
so no release; `concurrency`; macOS; the scripts that call GitHub.

## The way in

`git.commonty.org` is a custom domain of the control Worker
([control-plane.md](control-plane.md)). The controller places public Git on
boxes (two by default, on different homes where there are any), probes each
one's `/api/v1/health`, and sends each request to a ready one; a box not found
ready is never sent anyone, and reads are retried on another box. Each box's
own tunnel carries its origin, `git-<box>.commonty.org` to
`http://127.0.0.1:7490`, beside its SSH (`commonty tunnel add`). A box runs
`commonty-git` only while it is placed there. The earlier fleet-wide tunnel,
one token on every serving box, is retired.

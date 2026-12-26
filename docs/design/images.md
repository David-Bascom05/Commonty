# Images

Status: designed 2026-12-15 (David's decisions: one image library for CI
runners and remote computers; private images on Any box computers; a
repository's own images found by itself; Windows computers on the owner's
licensed box only). Being built.

One library of machine images. A CI job's `runs-on` and a new remote
computer both pick from it. It replaces the fleet's hard-coded runner
images (ci.md, Runner images) and the one NixOS guest image computers boot
today (compute.md, Built and not yet). It sits on storage (storage.md) for
where entries live, Git (git.md) for images defined in a repository, CI
(ci.md) for how a build runs and where private work may go, and compute
(compute.md) for system and home disks.

## Goals

- One library, one format, for runners and computers alike.
- An image is a definition, never an uploaded disk: every box builds what
  it runs from the definition (boxes never share builds).
- A private image is never readable by a box its owner does not control,
  except the box an Any box computer is placed on, which sees the recipe
  only, with a warning (Computers on Any box).
- Changing an image never changes a running computer behind its owner's
  back.

## The format

An image is one YAML file, in the shape of a workflow job: the same YAML,
the same `run:` steps, `env:` and `shell:`, so whoever writes workflows can
write images. It grows `core/ci/workflow/src/images.rs`'s `Image` (name,
labels, scratch, licence) and lives where images.rs already says, under
the repository's CI folder: `.commonty/images/<name>.yml` (or the folder
the repository's settings name, as for workflows).

```yaml
name: dev                    # unique in its owner's library
description: Rust and Postgres for the app
base: ubuntu-24.04           # nixos-25.11 | ubuntu-24.04 | windows-11, or owner/image
use: [ci, computers]         # what may pick it; both by default
labels: [dev]                # runs-on labels (ci only)
disk: 40G                    # the system disk's size
scratch: 0G                  # least a CI job may write (images.rs scratch_gib)
files: [images/dev/]         # more files from the same source, copied into the build
packages: [build-essential, postgresql-16, ripgrep]
setup:                       # stages; each ends in a layer
  - name: Rust
    run: curl -sSf https://sh.rustup.rs | sh -s -- -y
  - restart                  # a stage boundary: reboot, then go on
  - name: Check
    run: cargo --version
```

How each base expresses software:

- NixOS, natively. `nixos: dev.nix` names a NixOS module (a file in
  `files:` or beside the definition); `packages:` is shorthand for
  `environment.systemPackages` names from nixpkgs. No `setup:`: a NixOS
  image is declarative or it is a module. `nixpkgs:` pins the revision
  (default: the base's). The build is `make-disk-image` over the module, as
  `core/ci/image.nix` and `core/compute/images` do now.
- Ubuntu: `packages:` are apt names, taken from Ubuntu's dated snapshot
  (`snapshot:`, default the day the version was made), as the slim image's
  apt list is. `setup:` stages run as root in a build VM booted from the
  base, each stage a qcow2 layer over the one before (ubuntu-full's
  `plan.sh`), so a change late in the list rebuilds only from there.
- Windows: `packages:` are winget ids with a version
  (`Git.Git@2.47.1`); `setup:` steps are PowerShell by default; `restart`
  is a reboot between stages, as windows-lean's two stages are. `seal:`
  names the machine PATH directories, variables and per-job homes the
  executor gives every step (windows-lean's `Seal`, `guest.json`'s `path`,
  `env`, `homes`); the seal's check (nothing on that PATH writable by the
  job user) applies to every Windows image.
- `base: owner/image` builds on another library image's layers, as
  `commonty.nix` imports the guest. The base's version is pinned like a
  Git source (The two sources).

What the format does not hold, because Commonty adds it:

- The last layer is Commonty's, never the member's, and differs by use: a
  CI image gets the executor's guest side and the engine (ubuntu-full's
  `commonty.sh`, the NixOS `guest.nix`, Windows' `runner` user and raw-disk
  agent); a computer image gets the guest agent, sshd, cloud-init's seed
  and `/home` on the second disk (`core/compute/images/nixos.nix`). One
  definition with `use: [ci, computers]` makes two disks that differ only in
  that layer.
- Windows' licence: the base install with the box's own OEM key and every
  key scrub and scan (ci.md, Windows) run on every Windows image, outside
  the member's stages.

### The lock

Every box builds an image itself, so every box must fetch the same things.
The lock is what CI's full images already use (ubuntu-full's and
windows-lean's `lock.json`, `replay.py`): the first build runs with the
internet through the recorder; every later build, on any box, is answered
from the lock alone, each body fetched again from where it came and checked
by its SHA-256, the rest from a bundle pinned by its hash.

- A lock is recorded only on the image owner's own hardware, and signed into
  the version by the owner's device. Other boxes only replay it, so no
  stranger's box can choose what goes into someone's image.
- NixOS needs no recording: nixpkgs' pinned revision and fixed-output hashes
  are its lock.
- An owner with no box of their own: the image is built unlocked, each box
  fetching live with packages pinned by version (the apt snapshot, winget
  versions). Its page says "Not locked: each box fetches its own".

## The two sources

A repository's own images need no library entry (David, 2026-12-15): every
definition in its images folder is found by itself, and the repository's
own workflows use them by name or label at the event's commit (A
repository's own images). The library is for using an image anywhere else:
other repositories, computers, other people.

An entry in the library is one of:

- **A Git file**: a repository, a path to a definition in it, and a commit.
  Anyone with Read on the repository may add one. The definition and its
  `files:` are read at that commit, never at a moving ref.
- **Saved in the library**: the definition and its files kept in the entry
  itself, edited in the app. Each save is a new version.

Versions:

- Each entry has numbered versions (`dev@1`, `dev@2`). A version is the
  definition's bytes, its files, its base's version and its lock, named by
  the SHA-256 of them. Built disks are not part of it: every box's build of
  one version has a hash of its own (ci.md, Runner images: builds are not
  yet bit-for-bit the same).
- A Git entry is pinned to its commit. It may follow a branch: when a push
  to that branch changes the definition or a file it names, the owner's
  device writes the next version, pinned to the new commit. Unfollowed, the
  page shows "Newer commit on main" and takes it only when asked. A pin
  moves only by a newer signed record naming the version it replaces, as
  action pins do (ci.md, Actions; `pins::pin_step`).
- The base moves too: a fleet base (NixOS, Ubuntu, Windows media) gets a new
  version when the fleet moves its pin. An entry follows its base's new
  versions by default, so security fixes arrive; it may pin the base
  instead.

When a new version is made:

- Every box that keeps the image builds it, at idle priority (Building).
- CI: a label picks the entry's newest version ready on a box the job may
  run on. Placement prefers boxes that have it; while none has, the job
  waits up to 30 minutes (a fleet setting), then runs on the version
  before, and the run says which (the output names the image's version and
  hash, `Output.image`). A job pinned to a version (`image: dev@3`) waits
  for that version only.
- Computers: nothing changes until the owner chooses (Computers).
- A box keeps the version before until the next is ready and no job is
  still on it; the one before that is freed (ci.md's `previous`).

### A repository's own images

- Found, not added: every `.commonty/images/*.yml` (or the configured
  folder) at the commit a workflow runs from is an image of that
  repository. Its jobs name one in `runs-on` by its labels or as
  `image: ./<name>`; a repository's own image wins over a library label of
  the same name.
- It is read at the event's commit, as the workflow is, so a branch tests
  its own image change. A build is named by the SHA-256 of what it is made
  from (definition, files, base version, lock), so a commit that changes
  none of them reuses the box's build.
- It has the repository's visibility: a public repository's images are
  public and may build on any box for its public jobs; a private
  repository's build and run only on its owner's hardware.
- Its lock sits beside it in the repository (`<name>.lock.json`), recorded
  on the owner's hardware (`commonty image lock`) and committed; without
  one it builds unlocked (The lock).
- A pull request from someone without Write, or from a fork, that adds or
  changes a definition builds it only once someone with Write approved that
  revision, as its jobs run (ci.md, Who may trigger); every build runs in
  the build VM (Building) either way.
- Add to library is optional: it makes a Git entry pinned to the commit
  shown, for use outside the repository.

## Where entries live

- In the owner's storage space, in `images/`: the entry record (name, who
  may use it, source, following, its versions), each saved definition with
  its files, and each lock with its bundle. Records are signed by the
  device that wrote them, the newest counting, like repository records.
- Encrypted, as a private repository is: keys sealed to the owner's
  devices and to the owner's boxes. A box holds only ciphertext at rest.
- An organisation's entries live in its space; its keys follow grants
  (accounts.md, Access).
- Public entries are written in the clear, by the same rule as a public
  repository (git.md, Writing in the clear): going public or private is
  ordered by the users Worker first, and a device that missed a going
  private writes nothing in the clear. A public entry's source must be
  public: a Git entry's repository, or a saved entry's own definition.
- Built disks are never kept in storage. A box keeps its builds on its own
  disk; a private image's build is encrypted at rest with a key sealed to
  that box, opened only while a VM is booting from it.

## Who can use an image

Each entry is one of three, changed on its page:

- **Only me**: only the owner's devices pick it. For CI it is built and run
  only on the owner's own hardware. For a computer it goes wherever the
  computer is placed (Computers on Any box).
- **Organisation**: members with Read on it use it, those with Write edit
  it; for CI built and run on the organisation's own boxes (which ones
  count is ci.md's open question); for computers as Only me.
- **Public**: anyone uses it. It may be built on any box that can run it.

How it meets CI's rules:

- A job whose image is not public runs only on its owner's hardware,
  whatever the repository is, as a job with a secret does in Broker mode
  (ci.md, Where jobs run). A public repository's job on a private image is
  a private job for placement.
- Private and organisation images are built for CI only where their jobs
  may run.
- Computers on Any box do not change the private-CI rule, and nothing
  contradicts keeping it: a job stays owner-only because of what it
  carries (the private repository's code, secrets, logs, artifacts), not
  because of its image's recipe. Once a private image has been used for an
  Any box computer, its recipe has been seen by that box's owner, but no
  job, repository or secret has. A recipe with something secret in it
  belongs on My hardware only.
- A private repository's jobs may use any public image; the owner's box
  builds it.
- A Git entry from a private repository can only be Only me or
  Organisation.
- How `runs-on` picks (`library::resolve`): `./<name>` is the
  repository's own image; `owner/name` any entry the job's owner may use
  (Public, their own, or an organisation's they belong to), anything else
  refused. A label picks the repository's own image, then a built-in runner
  image, then the job owner's entries, its organisations', and the fleet's,
  in that order; never anyone else's, which only `owner/name` reaches. Two
  matches in one place is an error naming them, never a silent choice.
  Labels that name a built-in runner or any runner (`self-hosted`, `linux`,
  `x64`, `windows`, `ubuntu-*`, `macos-*` and the built-in images' own) are
  the fleet's alone: refused in a member's definition and never matched on
  a member's entry.

## Building

Which boxes build which images:

- Each box builds for itself; no box takes another's build.
- A box builds only images it can run: its architecture, KVM, the memory
  the build needs, and for Windows its own licence in firmware (MSDM). A
  box that cannot run an image never builds it and says why.
- What a box builds:
  - its owner's images marked Keep ready on it (on by default for images
    the owner's computers or CI use);
  - the image of a computer placed on it, before that computer starts or
    is reset;
  - a public image a CI job placed on it needs (placement prefers a box
    with it ready);
  - the fleet's own images, from the box's facts as now (ci.md,
    `windows-lean`), never by hand.
- A private build is delivered as a private job is (ci.md, Carrying a
  private job): the owner's device seals the definition, files, lock and
  base pin to the box's CI transport key, writes it to storage, and the
  controller carries a small notice (`image-build`). The box never reads
  the owner's library. A public build reads the public entry itself.
- A member's build runs in a build VM, as a CI job does: outward network
  only, the egress rules of compute (no mining pools, no port 25, nothing
  on the home network), its disk thrown away after. Only the fleet's own
  images, from the pinned Commonty revision, build on the host as now.

Limits, each a fleet setting:

- A box builds only while a quarter of its disk stays free once the image
  is in (now).
- Images take at most a third of a box's pool, built and cached together.
  Past it, the image used least recently goes first; an image a running
  computer or job uses never goes.
- On another member's box: an image at most 40 GiB built and two hours to
  build; its build time is charged to the allowance of the member whose job
  or computer needs it. A public image unused there for 14 days goes.
- One build at a time per box, under the current unit's caps: idle priority,
  a quarter of the memory (3 to 8 GiB) or what a Windows build needs.
- Caches on the box: the base layers (one Ubuntu or Windows base under
  every image on it); fetched bodies by SHA-256 (20 GiB); a Nix store for
  NixOS builds. Public images share one cache; each owner's private images
  have their own, encrypted like the builds, so a hit never tells one
  owner what another fetched.

How the build state is shown:

- A box reports each build with a small signed notice through the
  controller (`image-report`, as `job-report`): version, state, stage, and
  for private images nothing but ids. Its log is sealed to the owner and
  written to their space, like a private job's.
- Per image, per box: Waiting (why: busy, no room), Building (stage k of m,
  a progress bar, elapsed, and an ETA from that box's last build of the
  image), Ready (version, size, when), Failed (the stage, the log's last
  lines, the whole log), or Cannot build here (the reason: no Windows
  licence, too little memory, too little disk).

## Computers

### Computers on Any box

Decided by David 2026-12-15: a private or organisation image may be used by
a computer placed on Any box. The box it lands on builds the image, so the
box's owner can see the image's recipe: its packages and setup scripts.

- The UI says it in one generic line (David, 2026-12-15), the same shared
  string the Computers pages show under Any box: "Computers on other
  members' boxes are less secure." It is shown when a computer is made on
  Any box and on its page while it is so, with My hardware only beside it.
  What it covers, here and not in the UI: that box's owner can see the
  image's recipe (packages and setup scripts), and, as compute.md says
  (Secrets), is not kept out of a running computer by someone with
  physical access.
- The recipe goes to that box sealed to it, for that build only (Building),
  never the library entry or any other image.
- The home disk stays encrypted at rest on the box and in storage and is
  never given to the build.

- A computer is made from one version of one image, kept in its settings
  (`image: owner/name@n`; the `os` field goes).
- System disk: the image's version, copied into the box's own images and
  under an overlay (as now). Home disk: the computer's own, never touched
  by the image.
- The system disk is the computer's own once made: its first save stores
  all of it, not only its changes, so a move to another box never needs
  that box's build of the image.
- Reset system, keep my files (now "Rebuild, keeping /home"): a new system
  disk from the version chosen, newest by default; `/home` stays. What was
  installed outside `/home` goes; the dialog says so. Erase everything
  makes both disks again.
- A newer version is never put on by itself. When one is ready:
  - the Computers list and the computer's page show "Update available"
    with the version and what changed (the commit, or the save's note);
  - the box, which built it, writes `/run/commonty/image.json` in the
    guest through the guest agent (name, running version, newest version),
    and the image's login message shows one line from it on every SSH
    login.
- Cloning keeps the clone on its source's version.

### Windows computers

Decided by David 2026-12-15:

- A Windows computer runs only on its owner's own box, and only one whose
  firmware holds a Windows licence (MSDM), activated with that key as CI's
  Windows images are (ci.md, Windows). Never on Any box, never on another
  member's box, whatever their attestation.
- While it runs it holds the box's one Windows slot ("one instance ... on
  one device"). A Windows CI job placed there waits, or goes to another
  licensed box; a running Windows job keeps the slot until it ends, and
  the computer starts after it. A stopped Windows computer holds nothing.
- Its system disk is built on that box from the image, with the box's own
  key; the key never leaves the box, and the image's scrub and scan run as
  for CI. A Windows computer cannot move: if its box is lost it waits for
  that box (or a Reset onto another licensed box of the owner's).
- Windows has no virtio-serial driver, so there is no guest agent: the seed
  (login, SSH key, networks) is a raw disk read at first boot, as a CI
  job's request is, and Save now is crash-consistent only.
- A game server is a computer whose image is the game's (games.md): game
  images are library entries too.

### Other systems for computers

The library has CI's Ubuntu images, which are runners: they end in CI's
layer, and a computer cannot start from one. A computer's Ubuntu, Debian and
Fedora are library images of their own, never a second list: the library's definitions that say `computers` are what the controller takes,
what a box builds and what the app offers.

- The base is the distribution's own cloud image, pinned by hash. Ubuntu's
  pin, and the package snapshot's date, are the ones CI's full image has
  (`core/ci/images/ubuntu-full/source.json`), so the two move together.
  Debian 13 comes with the packages of its snapshot of the same day, Fedora
  45 as it was released.
- The computer's layer (`core/compute/images/cloud.nix`, one for all three):
  the guest agent, from pinned packages (Fedora has it), and the line
  at login that names a newer image. sshd and cloud-init are the cloud
  image's; the first-boot seed (`core/compute/box/src/seed.rs`) sets the
  login, DNS, the NICs and /home on the second disk.
- What differs by system is in its own file there. Debian's GRUB is set to
  the serial port, as a computer has no screen for it to draw on. Fedora
  sets its NICs with networkd, since through NetworkManager the internet's
  DNS and a private network's NIC came out wrong, and its SELinux stays on.
- It is built offline, in a build VM, into one file.
- The app offers an image once a box that may run the member's computers has
  it ready.
- What each costs a box, measured 2026-12-26: Ubuntu and Fedora 0.6 GB for
  the image, Debian 0.35 GB; as much again for its base, and as much again
  for the copy computers start from once one is made. Ubuntu was built in two
  and a half minutes on 4 cores without KVM, the downloads included. A box
  builds them at idle priority.
- A box builds them once the pinned revision (`core/compute/images/pin.json`)
  has them and `imageBuild.images` names them, both in one change.
- `debian-13` and `fedora-45` are bases of the fleet's own images alone. A
  member's image names neither until boxes build members' images on them.

## The UI

Git, a repository's Images tab (beside Packages and Actions):

- Every definition in the repository's images folder at the branch shown,
  found by itself (A repository's own images), each with its base, labels,
  use and build state per box (the states in Building), the repository's
  jobs using it as it is, with no step to add it.
- For each, optionally: Add to library (pinned to this commit, following the branch or
  not, Only me or Organisation; Public only for a public repository), and
  the library entries already pointing at it, with their version and
  whether a newer commit is there.
- A definition that does not parse is listed with why, as an invalid
  workflow is.
- Each build links its log.

Computers, Images (a view beside the computers list):

- The library: Mine, each organisation's, Public (the fleet's own first).
  Each row: name, base, source (repository and path at a commit, or Saved),
  who may use it, newest version, the computers on each version, build
  state per box.
- New image: Saved (a base picker; packages as a list; setup stages as an
  editor; for NixOS the module) or From Git (a repository, a path, a
  branch, follow or pin).
- An image's page: its versions (made when, from what, by which device),
  Edit (Saved) or Update (Git), Rebuild on a box, Who can use it,
  Duplicate as Saved, Delete. A deleted image keeps the versions computers
  still run until they are reset onto another.
- New computer's image picker (the Computers UI's slot) takes a flat list,
  one item per image the member may use for computers:
  `{ id: "owner/name", name, base: "nixos" | "ubuntu" | "windows" }`,
  the fleet's NixOS first and the default. Create sends the `id`; the
  newest version ready is taken and kept in the computer's settings. A
  version picker and the boxes that can run the image are additions to the
  same item later (`version`, `boxes`), never a change to these three.

## Migration

- The fleet's images become public library entries of the `commonty`
  account, Git entries on this repository: `nixos` (CI's guest and the
  computers' NixOS, one definition with `use: [ci, computers]`),
  `commonty`, `ubuntu-slim`, `ubuntu-full`, `android`, `windows-lean`.
  The bare `windows` image stays an internal base. Until the system account
  can be made (ci.md, Not yet), they are signed by the fleet's admin key,
  as public fleet files are (storage.md).
- Their definitions are YAML files in `core/ci/workflow/src/fleet/` (the
  repository keeps no top-level `.commonty`; inside the crate, so its tests
  read them and `library::fleet()` carries them) that name their existing
  Nix recipes, the flake checks that build them per use (`recipe: core/ci/images/ubuntu-full`), allowed
  only for the fleet's own images, built on the host as now. Member images
  never name a recipe.
- `core/ci/images/pin.json` and `core/compute/images/pin.json` become the
  entries' pinned commits; moving them is a new version.
  `GUEST_PROTOCOL` stays: a version whose guest speaks another protocol
  than the box's host is not used.
- `commonty-ci-images` and `commonty-compute-images` become one service on
  the box, the library's builder, with one catalog (the CI catalog, keyed
  by SHA-256, its `source` gaining `library: owner/name@version`).
  `ci.images` in the box facts stays for the fleet's images only.
- ubuntu-full's and windows-lean's input bundles move from GitHub release
  assets to the public entries' locks.
- Computers made before the library: `os: nixos` reads as `commonty/nixos@1`.
- Runner images were to be packages (ci.md, Packages): they are library
  entries instead.
- Compute's OS list (Ubuntu, Debian, Fedora, NixOS) becomes the bases
  NixOS, Ubuntu and Windows; Debian and Fedora can be added as bases later,
  shaped as Ubuntu is. Templates from a devcontainer.json become an import
  into a Saved image; templates from a saved computer are Clone.

## Built and not yet

Built:

- The format, a repository's own images, versions, entries and the rule a
  newer record keeps, `runs-on` picking, the picker feed and the fleet's
  images as definitions (`commonty_ci_workflow::library`,
  `core/ci/workflow/src/fleet/`).
- The library on the device (`core/git/remote/src/images.rs`): a
  repository's images read from its copy at a commit with their files and
  lock; entries as signed records in the member's own storage
  (`images/entries/<name>/`), each version's definition and files as one
  bundle (`images/defs/<sha256>`); add from Git, update to a commit, save,
  who may use it, follow, delete. Git actions `images`, `library`,
  `libraryPicker`, `libraryAdd`, `libraryUpdate`, `librarySave`,
  `libraryChange`, `libraryDefinition`.
- The pages: Git's Images tab (`app/web/screens/git/git.js`, `images`) and
  Computers → Images (`app/web/screens/images/`, screens `computerImages`
  and `computerImage`).
- The Computers picker: `invoke("git", { action: { do: "libraryPicker" },
  space: "" })` answers `[{ id, name, base }]`, the fleet's NixOS first.

- How builds stand: the box's builders (`os/services/ci/images.nix`,
  `os/services/compute/images.nix`, through `os/services/images/say.nix`)
  write each fleet image's state to `/var/lib/commonty-image-builds/`
  (waiting, building, ready, failed, cannot, with the reason; an image once
  ready stays ready while a newer build waits or fails); the control agent
  reports them (`Observed.image_builds`, at most 32); the controller's
  `image-builds` answers a member their own boxes' states by name and, per
  image, how many active boxes have it ready; the app puts them beside the
  library's images, asked at most once a minute.
- A computer made from a library id: `computer-create` takes `image`
  (`commonty/nixos` for now, `compute::IMAGES`), keeps it, and lists it;
  one made before the library lists as the fleet's image of its OS.

- A running computer told of a newer image: the compute service, every
  ten minutes, writes `/run/commonty-image.json` through the guest agent
  in each running computer whose system disk was made from an older image
  than the box has now (`host::behind`), and the box's status says
  `newerImage`, the control agent reports them (`Observed.compute_behind`)
  and the controller's computer list says `newerImage` for each; the NixOS image's login message reads it (in the image
  once its pin moves).

- Ubuntu, Debian and Fedora for computers (`core/compute/images`), in the
  library, taken by the controller and offered by the app once a box has
  them.

Not yet: boxes building Ubuntu, Debian and Fedora (the pin), Public and organisation entries (written in the clear by Git's
ordered rule; an organisation's space), boxes building members' images
(the build VM, the lock's recording and replay, delivery sealed to the
box), the Computers pages' Update available (they read `newerImage`),
Windows computers.

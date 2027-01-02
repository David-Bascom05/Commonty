# CI/CD

For the checks and release gate of Commonty itself, see
[Repository CI](repository-ci.md).

Status: designed 2026-12-05 (David, in conversation) and partly built (Built
and not yet, at the end). Open questions are listed near the end.

This page covers running members' workflows for their repositories on
Commonty Git (git.md): builds, tests, releases, packages and deploys, like
GitHub Actions. It sits on git (git.md, Collaboration, for the events) and
storage (storage.md, for logs, artifacts and caches).

## Goals

- Anything GitHub Actions can do, a member's repository can do here.
- A workflow written for GitHub runs here unchanged.
- No box sees a private repository, a secret or a private log unless the
  repository's owner controls that box.
- Unlimited CI on your own hardware.

## Workflows

- GitHub Actions' format: the same YAML, the same `on:`, jobs, steps,
  matrices, expressions, `uses:` and reusable workflows.
- Read from `.commonty/workflows/*.yml` by default. A setting in the
  repository's signed record (the repository's Settings tab) names another
  folder, such as `.github/workflows`, so a repository moved from GitHub
  runs as it is.
- The app's Settings gets a Git section.

## Engine

- Built on wrkflw (Rust, MIT, github.com/bahdotsh/wrkflw): it parses and runs
  GitHub Actions workflows without GitHub.
- We take it as far as it goes. Where it hits a wall, the wall is written
  down here and we move on; fixes go upstream where they can. We do not fork
  away from it.
- Not act (Linux only, its forks drifting) and not GitHub's actions/runner
  (it needs GitHub's own protocol).
- The job's VM is the security boundary, not wrkflw's sandbox.

Walls hit so far:

- wrkflw makes `github.*` itself, from the checkout and flat `GITHUB_*`
  variables, and takes no event file: `github.event.*` deeper than its
  variables, `GITHUB_EVENT_PATH`, `github.run_id` (a timestamp) and
  `github.server_url` (github.com) are not GitHub's. The guest gives it what
  it reads: the repository's address as the checkout's `origin` (so
  `github.repository` is right), the actor as git's `user.name`, `--tag`,
  `--base-branch`, `--activity-type` and `--changed-files`, and the event's
  values as `GITHUB_EVENT_*` variables, which its expressions read for
  `github.event.*`. Those reach its expressions only through the workflow's
  `env:`, which it evaluates, so only values that cannot hold an expression
  (no `${{` or `}}`) go there; every value is in its process environment.
  Upstream: an event-file option.

## Runs on the box

Decided by David in conversation, 2026-12-26: a run has no link to the app. Once
it is started it runs on the box, and the app is just how you see it. Built so
far: the warrant and its rules (`core/ci/core/src/warrant.rs`,
`core/ci/workflow/src/warrant.rs`), which nothing uses yet. Where another section says that a device
sends the next job, collects a result or runs a schedule, this one replaces it
once it is built.

The device that causes an event (a push, a pull request, a run by hand) leaves
one pack. The box runs all of it: jobs in order, matrix, artifacts between
jobs, concurrency, retries, checks and results. Any device can look, stop and
run again; none is needed.

### Who holds what

| Who | Holds |
| --- | --- |
| The device | the repository, the secrets, its signing key. Makes the pack, then has no part in the run |
| The box that runs it | the pack, the run's state, the jobs' VMs, the results |
| The controller Worker | for public runs, which box has them; for schedules and secrets, turns and passes ([run-secrets.md](run-secrets.md)). Nothing of a private run that names no secret |
| Another member's box | public runs only: the commit's number and a plan that is public anyway |

**The pack** has the plan (the workflows at the commit, the decision for each
job from Who may trigger, the action lock, the repository's settings), the
source, the run's key, the keys to its secrets, and the warrant. It is sealed
to the owner's own box. For a public run on another's box it is signed, not
sealed, and has no source and no secret.

**The warrant** is the device's signed word on what the run may do: which
boxes, which repository and commit, which jobs, the signed list of those that use
secrets, what each may write, and until when. It is the only authority. The box can start only
what comes from the pack: a job's inputs may come from the jobs before it,
but never its commit, its workflow, its secrets or what it may write.

**The standing pack** is left at each push to the default branch and is what
schedules run (one that names a secret: the commit the owner's device last
approved, [run-secrets.md](run-secrets.md), Schedules). A newer number replaces an older one. It ends after 366 days
without a push; any unlocked device of the owner renews it before that.

Private code runs only on the owner's own boxes, public code on any box.

### What is sent

| Message | From, to | Way | Taken only when |
| --- | --- | --- | --- |
| Pack | device, own box | the owner's space in that box's storage | signed by a device that is in the box owner's account now |
| Pack of a public run | device, any box | the controller places the run whole, as one job | the controller's permit, and the device's signature on the pack |
| Order: stop, run again (all, or what failed), let into an environment | any device of the owner | the same space | signed as above, its number higher than the last |
| State, live log, results | box, readers | the same space, sealed with the run's key; in the clear for a public repository, after masking | signed by the box, with the warrant |
| Turn, pass, call, end | box, Worker | HTTPS | signed by the box the warrant names |

- **Another member's push.** Their device makes the member's part of the pack;
  what it may do is in the owner's grant, which the box already has, and the box
  works out the plan itself. Jobs with secrets run only when their device listed
  them, signed, with the push ([run-secrets.md](run-secrets.md), The job list).
- **Attempts.** The box numbers a new attempt itself only for a job that names no
  secret and can write nothing. Any other needs a device's order or a turn.
- **Any device.** Today the key a box takes jobs from is on the one device that
  added it. The box instead takes the account's own devices, which it reads
  from the account's chain in the storage it already has. A removed device's
  packs and orders stop counting; the device that removes it leaves the
  standing packs again.
  When a warrant was made is that device's own word, so a removed one could
  date it back. Before anything counts a box's records by a warrant, whether
  its signer counted then rests on what the account itself keeps of a device
  that leaves, never on the warrant's time.
- **No Cloudflare** in a private run without secrets: the box finds the pack in
  its own storage.
- **Who can read a private run**: the run's key is kept with the repository's,
  so everyone with Read opens state, logs and results. A scheduled run's key is
  worked out from the standing pack's.
- **The live log** is the one of #1608, for every run and not only a site's.

### What a run writes

Results, checks, releases, packages and pushes to its own repository are signed
by the box and carry the warrant. A reader checks both by one rule. This takes
the place of the job token of #856, whose requests the app carried out. The
job's `permissions:` say what it asks for, the warrant what it gets, and branch
protection still holds.

- Public repository: the records count at once. A device signs them again when
  it next looks, so older apps see them too.
- Private repository: what a run writes is sealed with the run's key and joins
  the repository when a device next opens. The box is not given the
  repository's own key, which would open all of it for good.
- Another member's box may write results and checks, never a release, a package
  or a push. A public release from others' boxes still needs two that agree.
- Whether a release waits for a tap or goes public by itself when green is each
  member's choice: a default for the account, which starts as waiting, and a
  setting for each repository that can differ from it either way. Waiting, a
  person's device signs it. Going out by itself, the box's signature is enough,
  so whoever takes over that box can publish: the setting says so.

### When something is away

| Away | What happens |
| --- | --- |
| Every device | nothing stops but a job waiting for the owner's approval |
| The box, at the push | the push is done all the same. The pack goes to another own box that has the image; with none on, it stays on the device and goes when one answers |
| The box, in the middle | it goes on when it is back. Finished jobs stay finished. The job it was in runs again if it named no secret and could write nothing; else it fails and says the box restarted |
| The box, for good | a device moves the run to another own box after 15 minutes, by a signed order that numbers the new attempt. Only the newest attempt's results and passes count |
| Another member's box | the controller places the run again, as now |
| The Worker | private runs go on; schedules come late, once; jobs that name a secret, and public runs not yet placed, wait |

Nothing here delays a push or asks anyone to try again.

### What an attacker gets

| Who | Gets | Does not get |
| --- | --- | --- |
| The owner's own box, taken over | the code of the packs it has; false results for its runs; writes its warrants allow; for secrets see [run-secrets.md](run-secrets.md) | other repositories, a wider warrant, the repository's key |
| Another member's box | false results for the public runs it has, as today; the rule "a machine the author doesn't own" is for that | private code, secrets, releases |
| The Worker, or Cloudflare | that a public run exists; when schedules run. It can hold them back | code, logs, results, names in private runs; it cannot start or change a run |
| A stolen, unlocked device | what the owner can do, until it is removed | |
| A job's own code | its VM, the internet, what its warrant lets it write | the pack, the box, other jobs, the next jobs' secrets |
| An outsider's pull request | after an approval, a run without secrets that writes only its result; the same for every `workflow_run` that follows from it | everything else |
| Someone with Write | runs of what they push, with the secrets that branch may have, as on GitHub | settings, approvals |

### Proofs and tests

Proved in Lean, on the code that decides (`commonty_ci_core::warrant`): what
the box starts is within the warrant (`start_within_warrant`); a record counts
only within its warrant, for that very run (`record_within_warrant`); private code starts only on
an own box (`private_starts_at_home`); an older pack or order never replaces a
newer one (`only_newer_replaces`); an ended or removed signer's warrant starts
nothing (`start_within_warrant`, `removed_signer_starts_nothing`). The graph
itself (`graph.rs`) moves from the device to the box unchanged and stays
tested, not proved.

| Threat | Test (each written with its part) |
| --- | --- |
| A box changes its warrant, or has one of no shape | `a_changed_warrant_starts_nothing`, `a_warrant_of_no_shape_starts_nothing` (there now) |
| The app is needed after all | `a_run_ends_with_every_device_off` (VM: jobs in order, a matrix, artifacts, a retry) |
| A pack or order from a removed device, or another account | `only_the_owners_devices_are_heard` (the warrant: there now) |
| An old pack, or an order sent twice | `an_older_pack_or_order_is_refused` |
| A job's output changes the next job's rights | `an_output_never_widens_a_warrant` |
| A box writes more than it may | `a_record_past_its_warrant_counts_for_nobody` (there now) |
| Another's box makes a release | `anothers_box_writes_results_only` |
| Private code leaves the owner's boxes | `kept_home` (Lean, there now); `a_private_pack_is_sealed_to_own_boxes` |
| Power cut at any moment | `a_run_goes_on_after_a_cut`, at every write of the run's state |
| Two boxes run the same | `only_the_newest_attempt_counts` |
| A push waits for a box | `a_push_never_waits_for_a_run` |

### Older apps and boxes

| App | Box | What happens |
| --- | --- | --- |
| new | new | as above |
| new | old | the box does not say it takes packs, so the app sends it one job at a time, as today, while it is open |
| old | new | the box still takes single jobs, for two releases |
| any | new, with an old image | runs without secrets work; secrets need the new image |

A device never sends a run both ways.

### Which release

1. **The next app release:** the run page with its graph and live log,
   releases, packages. They need nothing below.
2. **The next Worker, then the next box release:** the box takes packs, orders
   and standing packs, and is off. The Worker gives turns and places public
   runs whole.
3. **The app release after it:** sends packs to boxes that take them; the app's
   own sender stays only for old boxes.
4. **Once all that [run-secrets.md](run-secrets.md), Before they are switched
   on, lists is true:** secrets, in the same order: Worker, box and image, app.
5. **Two releases later:** single jobs, and the app's sender, go.

## Jobs that depend on jobs

How it is built today; Runs on the box moves the graph to the box.

The device that dispatches a run holds its job graph
(`commonty_ci_workflow::graph`); no box does. A box is given one job and one
matrix leg at a time.

- The device evaluates what has to be known before a job is placed, with
  GitHub's rules (`commonty_ci_workflow::expr`): `needs`, a job's `if:` (the
  status functions included), `strategy.matrix` (lists, `include`, `exclude`,
  or a list or whole matrix from a job's output through `fromJSON`),
  `max-parallel`, `fail-fast`, `runs-on`, `environment`, `timeout-minutes`,
  `continue-on-error`.
- What a job cannot know travels in its signed input (`resolved`: `needs`,
  `matrix`, `inputs`). The guest derives the workflow it runs from the signed
  one (`commonty_ci_workflow::resolve`): that job alone, its one leg, those
  contexts filled in, and every secret it was not given read as empty, as
  GitHub reads it. A secret it was given is never written into the file.
  A job with `needs` or a matrix and no `resolved` is refused.
- A filled-in value is data. One holding `${{` or `}}` is refused, so a job's
  output can never become an expression that reads the next job's secrets.
- Outputs and the step summary: the guest adds a last step that writes them
  into the job's sealed artifacts (`commonty_ci_workflow::report`), as the
  engine reports neither. Annotations are read from the log.
- A job can report a leg only once, and only a leg that was sent.

### The run and the sender

The dispatcher keeps a run beside its queue (`<app dir>/ci/runs/`,
`core/git/remote/src/runs.rs`) and queues each leg once what it needs is
done. The app's sender takes the queue:

- A public repository's Linux job that needs nothing of the owner's goes to
  any box. Every other approved job (a private repository, Windows, Android,
  minutes used up) goes to one of the owner's own boxes that has its image
  ready, one at a time per box. A job that needs an OIDC token waits in the
  queue: the sender cannot give one yet. A job naming an environment goes only
  as that environment's rules say ([git.md](git.md), Environments).
- Size comes from the job's labels (`cpu-8`, `memory-32gb`; GitHub has no
  labels for this, so these are Commonty's), else GitHub's standard runner,
  and never more than the box's owner gives one job: the box publishes its
  limits beside its CI key. A box that publishes none is asked for 1 CPU
  and 1.5 GiB.
- Time is the job's `timeout-minutes`: else 6 hours on the owner's box and
  30 minutes on others', where it is at most 6 hours (the minutes are
  reserved from the account's month).
- A Windows job uses the box's own licence and its one Windows slot.
- A box the job was sent to signs its check, for own boxes as for public
  jobs, so a required check can pass on either.
- A box silent for a day has failed the job. `fail-fast` stops the legs not
  yet sent; one already on a box runs out.

`tests/ci/plan-repository.sh` works out every Linux, Windows and Android job
of this repository's workflows (not `release.yml`) and has the pinned engine
plan each one as written.

## Where jobs run

- Your own hardware: your boxes, and your computers running the app.
  Unlimited. A job for your own hardware goes from your app straight to your
  box, sealed to it; the control Worker only passes it on and never places
  it (decided with David 2026-12-06).
- Other people's boxes: 1k a month (assumed minutes, see Open), for public
  repositories only. A plain counter per account in the control Worker:
  public repositories are named, so the count hides nothing and needs no
  anonymous tokens. Any box may run a public job that holds no secret;
  secrets follow their mode (Secrets).
- When the allowance on other boxes runs out, jobs run on your own hardware,
  by themselves; nothing fails for it.
- A repository setting keeps every run on your own devices. No setting can
  force runs onto anyone else's.
- A banned account cannot start or continue jobs. Its boxes are treated as
  leaving immediately and receive no work; do not wait for them to finish
  jobs or acknowledge departure (accounts.md, Bans and download access;
  os.md, Removing a box). Attribute an abusive job to its authenticated
  submitter, not automatically to the hardware owner. Downloads of existing
  data follow the account's export deadline, including admin extensions.
- Private repositories, and deploys, run only on hardware the repository's
  owner controls. No technique keeps private code secret on a stranger's
  consumer PC: SEV-SNP and TDX are server-only, and cheap DRAM interposers
  break them (BadRAM, Battering RAM, DDRop).
- A public repository's release built on other people's boxes counts only
  when two or more unrelated boxes build identical output.
- Targets:
  - Linux: any box.
  - Windows (David's decision, 2026-12-07): a VM on a box with its own
    Windows licence.
    - The box's OEM key, read from its firmware (the ACPI MSDM table), used
      only on that same box and activated the normal way: no SMBIOS, SLIC or
      MSDM tables copied or spoofed (the terms forbid working "around any
      technical restrictions"). If it does not activate, the box offers no
      Windows, or its owner adds their own key as an owner secret.
    - Who may run jobs on it: the box's owner, and any member who holds a
      Windows licence of the same or a higher edition. The OEM terms' remote
      access clause: "Other users, at different times, may access the
      licensed device ... only on devices separately licensed to run the
      same or higher edition". A member confirms this once in Settings: an
      attestation naming the edition, signed and kept on their account.
      Placement requires it for a Windows job on someone else's box.
    - One Windows job at a time on a licensed box ("at different times";
      "one instance ... on one device, whether that device is physical or
      virtual").
    - No hand-off to GitHub-hosted runners.
    - Microsoft's evaluation ISO only for our own tests, never for runners.
    - How it is built (`core/ci/images/windows`): on the box, as root,
      outside the Nix store (`os/services/ci/images.nix`, image `windows`):
      Microsoft's media, from Microsoft only and checked by hash
      (`media.json`: the consumer ESD Media Creation Tool downloads,
      laid out as installation media by wimlib; Microsoft's download page
      refuses scripted requests), installed unattended
      (`autounattend.xml`) with the box's OEM key from MSDM, which goes
      only into the answer file on a disk in memory and is never printed
      or logged. `provision.ps1` activates the normal way, clears the key
      (`slmgr /cpky`), deletes every copy Windows and Setup keep
      (`BackupProductKeyDefault`, `DigitalProductId`, the answer file,
      Panther and Setup's logs), clears the page file at shutdown, and
      `build.sh` then searches the whole disk, registry hives included,
      for the key as text and UTF-16, and throws the image away if it is
      there (`ci-windows-scan` checks the search with a dummy key). The
      image is readable by the CI user only.
    - The guest: UEFI with Secure Boot (OVMF with Microsoft's keys), a TPM
      per job (swtpm, its state in memory), NVMe disks and an e1000e NIC,
      all with drivers in Windows. Windows has no fw_cfg or virtio-serial
      driver, so the request, source and output travel on raw disks, each
      named by its first sector (`vm.rs`, `launch_windows`); the request
      disk lives in the runtime directory in memory, like a Linux guest's
      fw_cfg file. The executor's guest side runs as SYSTEM (raw disks
      need it); the engine and every step run as `runner`, a plain user
      with a new password each boot, given only the job's workspace and
      artifacts (`runas.rs`): no step reads the job's disks, the licence
      state or the registry's protected keys.
    - Tested with one level of virtualization (`ci-vm-windows-disks` keeps a
      job's disks from the test VM, `ci-windows-one-level` runs them on the
      machine itself and checks the output). Not inside the NixOS test VM:
      QEMU's AHCI crashes there (`ahci_commit_buf` on a command already
      reset, once Windows, slowed down by the nesting, resets the port), and
      can on a busy machine too,
      so Windows is installed on and given NVMe disks instead.
    - `windows-latest` and `windows-2025` (David's decision, 2026-12-10:
      lean first): what Commonty's own Windows jobs use
      (`core/ci/images/windows-lean`): Visual Studio 2022 Build Tools'
      C++ workload, rustup (stable, MSVC, clippy, rustfmt, in `C:\rust`,
      read-only to jobs: each job gets a `RUSTUP_HOME` of its own seeded
      from it, small files copied and the rest hard-linked, and its own
      `CARGO_HOME`), Node LTS, Python 3 and 7-Zip, with the
      base's Git, Git Bash and PowerShell 7; the newest of each when
      recorded, pinned by the lock. Recorded and replayed as below, two
      stages (install; after a restart, every tool checked and a crate
      built with MSVC, then sealed). The image's machine PATH and variables
      go into `guest.json` (`path`, `env`, `homes`) at the seal, and the
      executor gives them to every step; the seal fails if a directory on
      that PATH, or a file in one, is writable by the job user or its
      groups.
    - GitHub's whole tool set (`core/ci/images/windows-full`), a later
      option built on no box (the recipe and its fixes kept):
      runner-images' windows-2025 template on the box's own Windows, its
      network recorded and replayed as the full Ubuntu image's is
      (`replay.py`), one stage per restart of the template, each a qcow2
      layer. On the box, as root, outside the store, like the base. Where
      it differs: GitHub's helpers take Windows 11 x64 for Server 2025
      (`compat.ps1`); Visual Studio Community, not Enterprise (David's
      decision: Build Tools' and Community's components); the client's
      optional features instead of Server's; no Docker, Service Fabric,
      TESTSIGNING (Secure Boot), Windows Update (its client checks
      Microsoft's own certificates, so it cannot be recorded), .NET 3.5
      (Windows Update only), Visual Studio's SSIS extension (its own
      installer never finished in the build VM; the other extensions go in
      with VSIXInstaller's `/admin /shutdownprocesses`, waited for by itself:
      GitHub's helper's `Start-Process -Wait` also waits for a process it
      leaves running) or Sysprep
      (the image keeps the box's activation). A stage runs only from a
      disk whose manifest carries the build's own key's MAC, from a copy
      only SYSTEM reaches (`windows/stage.ps1`). The stage's CA goes into
      the machine's store and into the programs' own (Node's, Python's,
      pip's and OpenSSL's by variable; each tool-cache JDK's `cacerts`;
      MSYS2's, which pacman checks), and each stage takes it away again,
      checked. Stage disks are 256 GiB, as GitHub's runners' are (C: grows
      to fit over WinRE's partition, which Setup put after C:; WinRE is
      turned off, as GitHub's cleanup deletes `C:\Recovery` anyway). The last stage removes the stage task, its key and the
      install user, checked inside and then from outside (`check.sh`).
  - macOS: members' Macs only. Apple's licence lets macOS run only on Apple
    hardware, and Linux on Apple chips (the XNU route) is ARM only.
  - Android: an emulator on Linux, and real phones over USB (Runner images).

## Job isolation

- One microVM per job, made for the job and destroyed after.
- Its disk is throwaway and encrypted with a key made for the job and
  dropped at its end, so nothing is readable after (by QEMU on QEMU, and by
  ZFS on the attempt's dataset on either engine: VM engines).
- Its disk is a thin overlay on the shared, read-only image (David's
  decision, 2026-12-11): nothing is reserved for the image's virtual size,
  and the guest sees at least that size. The job's scratch caps what it
  writes: each attempt's disks live on a ZFS dataset of its own whose quota
  is the job's scratch, made as root before the attempt and destroyed after
  (`disks.rs`, in `/data/ci-disks`, root's alone; a unit of its own before and after the attempt's, outside its mount namespace), so the cap
  holds however fast the job writes. A watch stops the VM once the overlay
  passes its share, or cannot be measured, so the attempt ends saying why
  (`host.rs`, `Watch`). A box admits a job only while a quarter of the pool
  stays free, counting what the jobs running beside it may still write;
  admission and its record are one step under one lock. One job may write
  64 GiB at most on any box (`os/services/ci/capability.nix`); a box whose
  spool is not on ZFS runs no job.
- The job holds one token, good for that job alone and only while it runs.
- A job reaches the network outward only: never the box's own services or
  another job. Its connections are under hosted computers' own rules, made
  from the same lists (compute.md, the egress rules; `os/services/egress.nix`):
  not the home's networks whatever addresses they use, not port 25, not a
  mining port. No attempt starts before they are loaded.
- On a stranger's box this protects the box from the job and jobs from each
  other. It does not hide the job from the box's owner, which is why only
  public code without secrets goes there.

## VM engines

Decided by David, 2026-12-22: Cloud Hypervisor beside QEMU, the default for
Linux; QEMU stays fully supported, and Windows stays on it until Windows
passes its VM tests on Cloud Hypervisor on Intel and AMD runners. The same
choice covers remote computers, game servers and sites (compute.md, VM
engines).

- One engine type for CI and compute (`core/vmm`, `commonty_vmm::Engine`:
  `qemu`, `cloud-hypervisor`). A box's choice per OS is `Engines`
  (`commonty.ci.engines` in its OS: Linux `cloud-hypervisor`, Windows
  `qemu`). Each job gets its engine when its attempt starts
  (`vm::Installed::engine`, logged as `runs on <engine>`): the box's choice
  for the image's OS, if the image boots there and the box has the engine,
  else QEMU. No job or workflow names its engine.
- An image says which engines it boots on (`engines` in the catalog, from
  the `engines.json` its build leaves beside the disk, `core/ci/image.nix`);
  one without names QEMU only, so a box with images built before this runs
  them on QEMU until its images are rebuilt from a pin that has it. Images
  boot on both: a hybrid disk (GPT with a BIOS boot partition and an EFI
  system partition), GRUB for both, no menu wait. The full Ubuntu image
  and the Windows images name QEMU only for now.
- Cloud Hypervisor comes from nixpkgs (`cloud-hypervisor`, with
  `OVMF-cloud-hypervisor`'s `CLOUDHV.fd` as its firmware and `passt` for
  its network), a new system component on every CI box (approved by David).
  No new Rust library: the launch is a command line, and a job's VM is
  never talked to (no API socket).
- How each launch property maps (`commonty_vmm::ch`, checked by
  `ch::check` on every command it builds and in each crate's tests):
  - QEMU's `-nodefaults -display none -monitor none`: Cloud Hypervisor has
    no display or monitor; its console is `off`, its serial port `null`
    (output discarded, never a file; `off` leaves a guest spinning on a
    missing UART, measured), no debug port, and no API socket for a job.
  - Sandboxing: seccomp on (`--seccomp true`), and Landlock on, limiting it
    to the files its configuration names plus the overlay's backing image,
    read-only (`--landlock-rules ...,access=r`; nothing else is allowed).
    An image in layers (the full Ubuntu image: a base, one per build stage
    and ours) has each named too, read-only, as the executor finds them in
    the qcow2 headers, and only in the Nix store or the image's own folder;
    ten files beneath a job's disk is Cloud Hypervisor's limit
    (`cloud_hypervisor_reads_every_layer_of_an_image`).
    A guest image starts its job on either engine: the request comes on a
    disk here and through fw_cfg on QEMU, and the full Ubuntu image's unit
    takes either (`.github/tests/test_guest_units.py`).
  - Devices: virtio-blk disks, one virtio-net only for an outbound job,
    vsock for the result, and its entropy device. No VFIO, virtio-fs, pmem,
    vDPA, user devices or a second NIC; `ch::check` refuses each.
  - `-no-reboot`: Cloud Hypervisor has none. A guest that reboots drops
    its result stream, so the attempt fails and its VM is killed, as on
    QEMU; nothing of the job runs before the guest opens that stream.
  - CPU: the host's model without VMX or SVM (`nested=off`); QEMU's job VM
    has its default model, also without them.
  - Memory: the same 256 MiB of the job's admission left to the VMM, under
    the same unit cap. Always shared (a memfd mapped shared): unshared,
    Cloud Hypervisor 52 maps its memfd privately, and every page the guest
    touches is charged twice to the unit (measured: anon and shmem each the
    guest's size), so a job writing hard was killed by its cap below its
    own memory (`ci-vm-thin` found it; `ch::check` refuses unshared memory).
- The request, source and result (Linux guests): QEMU's fw_cfg and
  virtio-serial do not exist there, so the request is a read-only raw disk
  in the runtime directory (in memory, as fw_cfg's file was), named by its
  serial (`cmtci-request`) and its first sector, as a Windows guest's is;
  the source is the next disk (`cmtci-source`, still `/dev/vdb`); the
  result goes over vsock to the host, port 1027 (`vm::RESULT_PORT`), which
  Cloud Hypervisor hands to the Unix socket `vsock.sock_1027` the executor
  listens on in the attempt's runtime directory. That vsock is the VM's own
  Unix socket, not the host-wide vhost-vsock: the guest reaches only the
  socket files that exist there. The guest tells the engines apart by the
  request disk (`guest.rs`, `cloud_hypervisor`); what host and guest
  exchange is unchanged (guest protocol 3).
- Networking, preserved exactly: QEMU's user-mode stack is replaced by
  passt (`commonty_vmm::passt`), a user-mode stack too, behind the VM's
  vhost-user NIC, started per job as the CI user. Every connection the
  guest makes is a socket of the CI user, so the egress firewall by socket
  owner (`os/services/ci`) holds unchanged. As QEMU's: IPv4 only, the guest
  at 10.0.2.15 behind 10.0.2.2, nothing forwarded in. Tighter: the gateway
  is not the box's loopback (`--no-map-gw`; QEMU's is, refused by the
  firewall), and no DNS relay (guests use public resolvers). passt
  sandboxes itself in namespaces of its own, which needs a host that lets an
  unprivileged user make one: a box does (NixOS restricts none, and the
  attempt's unit sets only `NoNewPrivileges` and `ProtectHome`); Ubuntu's
  AppArmor does not, so GitHub's runners lift that before the tests
  (repository-ci.md, VM tests). Its sandbox is never turned off. A passt that
  ends before the guest connects fails the attempt at once, saying so
  (`a_network_that_ended_is_said_at_once`). The
  `ci-egress` tests check the network on both engines: the internet is reached, the
  box's own addresses, its LAN (on public addresses too), the gateway, the
  metadata address, port 25 and a mining port are not.
- Disk encryption, decided with evidence: Cloud Hypervisor reads qcow2,
  backing files included, but not qcow2's LUKS encryption, and refuses an
  encrypted image (measured on 52.0). dm-crypt would need a loop device and
  a block-device overlay per job, made by root. Instead the attempt's ZFS
  dataset (Job isolation) is now its own encryption root: AES-256-GCM under
  a raw key made for the attempt and given to `zfs create` on a pipe,
  written nowhere, gone when the dataset is destroyed or the box restarts.
  On Cloud Hypervisor the job's disk is a plain qcow2 overlay on it; on QEMU
  it stays QEMU-encrypted as before, on the encrypted dataset. Every job
  disk is already on a box pool encrypted at rest (os.md, Disks).
- Windows on Cloud Hypervisor is not built: no Windows image boots there
  yet. Cloud Hypervisor has only virtio devices, and Windows has no virtio
  drivers of its own (its disks are NVMe and its NIC e1000e on QEMU), and
  its firmware has no SMM, which OVMF's Secure Boot needs, while Windows 11
  requires Secure Boot and a TPM (swtpm would work: `--tpm`). The switch
  exists (`engines.windows`), and a Windows job on a box set to Cloud
  Hypervisor is refused, never run differently, until an image declares
  it.
- Measured on a Ryzen machine (KVM, bare metal; medians):
  - a CI job's VM (the NixOS guest, 2 cores, 768 MiB, an outbound NIC):
    launch to its CI unit run and the VM gone, QEMU 5.6 s, Cloud Hypervisor
    6.0 s (5 runs each; UEFI firmware where QEMU boots SeaBIOS); the VMM's
    peak memory, QEMU 430 MiB, Cloud Hypervisor 386 MiB and passt 16 MiB;
  - a computer's VM (the NixOS computer image, 2 cores, 2 GiB, root and
    home disks): launch to its login prompt, QEMU 14.4 s, Cloud Hypervisor
    14.3 s (3 runs each); the VMM's memory 30 s after, QEMU 523 MiB, Cloud
    Hypervisor 465 MiB plus passt's 16 MiB;
  - nested in the VM test box, the `ci-vm` job reached its result in about
    16 s on Cloud Hypervisor against 23 s on QEMU.

## Triggers

Every GitHub Actions trigger. Each comes from a signed record (git.md,
Collaboration), and the runner gives it GitHub's event shape, so
`github.event.*` and the `on:` filters (branches, tags, paths, types) work
unchanged.

```
push                          a tip record: a branch or tag moved
create / delete               a tip record: a new ref, or one deleted
pull_request                  pull records: opened, synchronize (a new revision),
                              reopened, closed, edited, labeled, unlabeled, assigned,
                              unassigned, review_requested, ready_for_review,
                              converted_to_draft, auto_merge_enabled, ...
pull_request_target           the same, running the base branch's workflow
pull_request_review           review records: submitted, edited, dismissed
pull_request_review_comment   line comment records
issues                        issue records: opened, edited, closed, reopened, labeled,
                              assigned, milestoned, locked, pinned, transferred, deleted
issue_comment                 comment records on issues and pull requests
label / milestone             label and milestone records
release                       release records: created, published, prereleased,
                              released, edited, deleted, unpublished
workflow_dispatch             a run asked for by someone with Write, typed inputs
repository_dispatch           a run asked for with an event type and a payload
schedule                      the cron lines of the default branch's workflows
workflow_run                  another workflow's run requested, running or finished
workflow_call                 reusable workflows
check_run / check_suite / status   signed check records
fork                          a fork made (git.md, Forks)
watch                         a star
public                        a repository going public
branch_protection_rule        a protection rule changed
deployment / deployment_status   environments' deployments
registry_package              a package published (Packages)
member                        someone given or losing access (accounts.md, Access)
merge_group                   a merge queue candidate (git.md, Merge queue)
gollum, discussion, discussion_comment, page_build
                              when wikis, discussions and hosting exist
```

- Workflows come from the event's commit: a push's and a pull request's
  own, everything else the default branch's, as on GitHub. A pull request
  runs its head commit (`refs/pull/<n>/head`): merging happens on a device,
  so there is no merge commit to test. The merge queue is the exception: its
  candidate is the merge itself, raised as `merge_group` (git.md, Merge
  queue).
- GitHub's filter rules: `branches`, `tags`, `paths` and their `-ignore`
  forms, `!` patterns, the last match deciding; a workflow with only branch
  filters skips tags and the other way round; paths are not read for tags,
  nor when a diff has over 300 files (it runs). `types:` defaults as
  GitHub's (`opened`, `synchronize`, `reopened` for pull requests). Cron
  lines in UTC, five minutes apart at least. `workflow_dispatch` inputs are
  typed and checked (string, boolean, number, choice, environment).
- An invalid workflow is listed with why, first in the run list of the
  device that took the push, until its branch is pushed again; it stops
  nothing else.

### Who may trigger

Decided 2026-12-07 (David):

- A pull request from someone without Write on the repository, or from a
  fork, waits until someone with Write approves that revision, and never
  gets a secret, whatever the mode (`pull_request` and
  `pull_request_target` alike). Nor does any `workflow_run` that follows from
  it, unlike on GitHub (not built: no `workflow_run` is raised yet).
- Public jobs use the 1,000-minute allowance on other people's boxes, then
  run on the owner's own hardware by themselves.
- Private repositories, deploys (a job naming an environment), and
  repositories set to their own devices run on the owner's hardware.
- A job that reads secrets, asks for an OIDC token or calls a reusable
  workflow follows the owner's secret mode (Secrets).
- These rules are `commonty_ci_core::trigger`, proved on that code
  (proofs/code/ci-lean: `outsider_no_secrets`, `unrestricted_only_by_mode`,
  `outsider_waits`, `stranger_runs_only_approved_content`, `kept_home`,
  `owner_mode_home`; that every decision passes
  the executor's placement check is tested over every request).

## Nested virtualization

A Linux job can run virtual machines of its own (this repository's VM tests
do) only on the box of the owner whose job it is: the executor gives the
guest the CPU's VMX or SVM when the job is private (which start.rs admits
only under the box owner's own permit), is not a fork's, and the box's
installed configuration leaves `nested_virtualization` on (the default).
QEMU gets `-cpu host`; Cloud Hypervisor `nested=on`. The sender never
carries a job whose text names KVM as a public job. A job that needs
virtualization without saying so is not found by that, and runs elsewhere
without it.

Threats: a stranger's job attacks the host kernel's nested KVM code, the
largest surface nesting opens: it gets no virtualization
(`launch_has_no_console`, which also checks the CPU given per job and
owner's switch). The owner's own workflow can, as their own code on their
own box.

## Android emulator jobs

A job whose step uses `reactivecircus/android-emulator-runner` runs on the
`android` image on the owner's own box (it needs nested KVM), and that step
is replaced by one that boots the image's own emulator, runs each line of
`script` as the action does, and stops it. The action is not fetched, and its
other inputs (`api-level` among them) are ignored: the image has one system.
This repository's workflows do not use the action; not run on an emulator
yet (needs a box).

## Failing at once

A run has failed the moment a job that counts has: not when its last job
ends. The job is named and the rest counted ("failed, 3 still running").
"Counts": every job but one with `continue-on-error`; a job that is to be
tried again counts only once it has reported. It holds for steps too: the
box tells the owner's device as soon as a step fails the job, and the job
goes on to its clean-up steps.

What the run says:

- `commonty git runs` lists runs still going first, with those words.
- The device notifies once, naming the job.
- The merge queue reads the same state (`Runs::live`, `failed`) as it reads a
  failed check, and takes the pull request out while other jobs still run.

What happens to the other jobs is the workflow's choice, else the
repository's (`commonty git on-failure <repo> finish|stop|default`), else by
the event: the merge queue stops, everything else finishes. A workflow says
it in a comment above its first key, since GitHub refuses a workflow with a
key it does not know:

    # commonty: on-failure=stop

Stopping ends the jobs still running (their boxes are free at once) and never
starts those waiting. Each is recorded as `stopped`, "stopped, because <job>
failed", never cancelled or failed. A job whose `if:` uses `always()`,
`failure()` or `cancelled()` still runs, and the failed job itself runs out.
Within a matrix, GitHub's `fail-fast` alone says what happens to the other
legs.

A job sent to a box by hand has no run: its owner stops it (the app's
`stopJob`), and nothing it made is collected.

Threats: a box lies that a step failed (it could as well report the job
failed; it changes only its own job's run); another account stops a job
(`job-stop` takes the box owner's proof, as `job-send`); a stopped box's late
result (the job is no longer waited for, and a leg reports once).

Deploy the controller before the app: an older one refuses the `failing`
report and `job-stop`. A box on an older release reports only at the end and
does not stop a job it has taken.

## Caches on the owner's box

Built, for queued jobs on the owner's own boxes. Each job of a repository's
workflows has, for each runner image, a cache disk on the box, under the
owner's key, so a box that changes hands starts cold (`ci.cachesDir`,
at most `ci.cacheGiB` on disk in all, 64 by default): a matrix's legs share
their job's, so jobs running side by side do not replace each other's, and a
job with none yet starts from the one the repository's other jobs wrote last.
What one job built reaches another only that way. A job gets a thin
copy-on-write overlay of its disk,
mounted at `/var/cache/commonty`: the engine keeps what `actions/cache` saves
there (so a cargo target saved by one run is there for the next), and Nix
reads what earlier runs built as a local binary cache before fetching. Only a
passing push, schedule or dispatch run of the default branch keeps its
overlay, which then is the disk; every other job's is thrown away with the
job. Over the limit, the guest drops the oldest saved entries, and the box
the disks written longest ago. The disks are plain on the owner's box, under
whatever its pool is encrypted with. Windows jobs, public jobs and jobs sent
by hand have no cache.

Threats, and the test for each:

- A pull request poisons what the default branch reads: its overlay is never
  kept (`only_a_kept_overlay_becomes_the_base_and_the_oldest_go_first`; the
  sender's write bit in `sender_tests`).
- A run replaces the disk while another job reads it: each job's overlay is
  over its own name for the disk it started on (the same test).
- A fork's, tag's or release run reads it: it is given none (`sender_tests`),
  and input naming a cache for a public or fork job is refused.
- A stranger's job touches it: it has no cache field (same refusal).
- A box's next owner reads the last one's: the owner is in the disk's name,
  and a job without one has no cache (`a_new_owner_gets_nothing_of_the_last_ones`).

Not run here: a VM mounting the disk, and the warm Nix store (needs KVM).

## Speed of a full queue run

Not measured on a Commonty box. GitHub's side is measured (the queue's run of
#363, 2026-12-22): Linux and Windows jobs took about 830 job-minutes, of which
44 VM tests took 729; the longest VM test 57 minutes; wall clock 109 minutes,
set by the macOS jobs, which stay on GitHub. The estimates below assume a box
as fast per job as GitHub's runner, running one job at a time. The owner's
device now sends a box jobs while their sizes fit what it says it has (its
cores, its memory less 4 GiB, at most `ci.jobsAtOnce`, 4 by default, one of
them Windows), so a box with room for four divides the one-box column by up to
four; not measured. The host's computers and services share that memory and
are not counted beyond the 4 GiB.

| Case | What runs | One box | Four boxes |
|---|---|---|---|
| Empty store | everything, as GitHub's empty runners do | about 14 h | about 4 h |
| Widely used crate, warm store | everything that depends on it: most VM tests; third-party crates and unchanged images come from the cache | about 10 to 14 h | about 3 to 4 h |
| Small change, warm store | unchanged test results come from the cache; each job still boots and checks | about 2 h | about 40 min |

The warm figures are the least certain. They need the default branch's runs
to have saved the results and caches large enough for them (64 GiB by
default may not be, since each job's disk holds its own copy of what jobs
share). Of a matrix's legs saving at once, only the last one's additions stay.

What would help most, in order: one store that jobs add to, not a disk per
job; then faster boxes.

## Secrets

How secrets reach a run that no device watches, decided 2026-12-26, is in
[run-secrets.md](run-secrets.md). Below is what is built, and the rules on who
may have one, which stay.

- Secrets per repository and per environment, as GitHub has. Environments
  keep GitHub's protection rules (required reviewers, which branches deploy).
- Short-lived OIDC tokens: a job asks for a token naming the repository,
  ref, environment and workflow, in GitHub's claim names, so a cloud's trust
  policy for GitHub carries over, and swaps it at the cloud for a credential
  that lasts the job. No long-lived deploy keys needed.
- Three modes, in Git settings:
  - Broker (the default): a job that uses a secret runs whole on the
    owner's hardware, and the secret never leaves it; the workflow's jobs
    without secrets run where they are placed. Per job, not per step
    (David's decision, 2026-12-08): handing one step to the owner's hardware
    in the middle of a job placed elsewhere would run the secret with what
    the stranger's box made (the workspace, its builds and scripts), so the
    untrusted box would choose the code that runs with the secret, and
    whatever that step wrote would go back to it. Proved as proof 2
    (`brokered_home`), and the executor admits brokered material only on
    the owner's hardware (`broker_material_home`).
  - Owner's hardware: any job that uses a secret runs entirely on the
    owner's hardware. With the broker per job this places jobs as the broker
    does.
  - No restrictions: secrets go wherever the job runs, strangers' boxes
    included. Clearly warned, every time it is turned on.
- Secrets are kept encrypted in storage, opened only on the owner's
  hardware (or, with no restrictions, by the job they were given to). Each
  value has a key of its own, sealed to every one of the owner's devices and
  boxes; the record is signed by the device that wrote it, the newest of a
  name counts, and the account's, the repository's and the environment's
  secrets of one name narrow in that order, as on GitHub. Names follow
  GitHub's rules.
- The mode and the other CI settings are signed records: the account's Git
  settings, and each repository's (workflows' folder, mode, own devices
  only, optional expiry for artifacts and caches). No restrictions is
  refused without the time its warning was confirmed.
- Masked in logs, as on GitHub: in the job's VM as it runs, and again on the
  device before a log is stored.
- The OIDC issuer is `https://oidc.commonty.org` (decided 2026-12-07): the
  controller Worker under its own name, its RSA key a Worker secret
  (`OIDC_KEY`), discovery at `/.well-known/openid-configuration` and keys at
  `/.well-known/jwks`. A job never holds its owner's keys: the owner's
  device signs a grant naming the job's claims (its `github` context) and
  how long it may be redeemed; the job presents it as GitHub's
  `ACTIONS_ID_TOKEN_REQUEST_TOKEN` at `ACTIONS_ID_TOKEN_REQUEST_URL` and gets
  a five-minute RS256 token, with GitHub's claims and subject
  (`repo:<owner>/<repo>:environment:<env>`, `:pull_request`,
  `:ref:<ref>`). The controller checks the grant's device speaks for the
  account whose username owns the repository. A grant is bound to its job
  and fails closed: it gives tokens only once the owner's device has begun
  it (`POST /grants`, `oidc-begin`), and none once that device ends it
  (`oidc-end`, sent when the run is stored) or the controller sees its
  placed job finish or cancelled, or no longer knows the job. Both are
  signed client requests whose nonce is taken once per signer; the record
  is kept by the grant's own id (the hash of its signed bytes) until the
  grant expires. Whether the job goes through the controller is signed in
  the grant, so begin and placement may come in any order. The rule is
  `commonty_ci_core::oidc::may_mint`, proved on that code
  (`mint_only_live`, `pruned_mints_nothing`). Tokens only for the audiences
  the workflow names
  (`with: audience:`), or the default (`https://git.commonty.org/<owner>`);
  at most 20 tokens, each with its own `jti`. A grant is material like a
  secret: it follows the mode.

### Artifacts between a run's jobs

The sender keeps what each finished job uploaded while the run is going,
and hands it to the jobs after it: a second commit in the sealed source
bundle, a folder an artifact, named by the signed input. The guest lays it
out and uploads it again before the job's steps, so `download-artifact`
finds it. A job with artifacts to take goes to the owner's own box: another's
box builds a public job from the public repository alone. An artifact name
holding characters a shell reads is not carried (checked by
`earlier_artifacts_are_uploaded_again_before_the_jobs_steps`), and nothing
but regular files under an artifact's folder is kept, so an uploading job
cannot write outside it (`what_a_job_uploaded_goes_to_the_jobs_after_it_until_the_run_ends`).

A run also shows `summary.md` beside its log and artifacts: the log's
annotations (GitHub's `::error`, `::warning`, `::notice`, at most 50), the
job's outputs and its step summary. Read it with `commonty git run-output
<repo> <run> summary.md`. In the app, a run of the member's own repository
shows it under **Summary**, drawn by the README's renderer, which never reads
markup, with links left as text (a job writes it, a stranger's too); at most
256 KiB. Runs still going are listed first, failed as soon as a job is. The
repository's settings set and delete its secrets and choose what a failed job
does to the others. A shared repository's are its owner's alone
(`a_shared_repositorys_secrets_and_ci_settings_are_refused`).

### Repository secrets on queued jobs

Built: `commonty git secret-set <repo> <NAME>` (the value on stdin), with
`--branches` and `--workflows` to hold it to some; `secrets` lists names,
never values; `secret-delete`. Each secret is one signed record in the
owner's private storage (never beside a public repository), its value sealed
to a key kept with it. When a queued job is sent, the device takes the names
the job's text reads (the job and the workflow's `env`), keeps those the
run's ref and workflow may have, and puts them in the sealed delivery to the
owner's own box; the signed input names each by a random reference. Such a
job goes only to the owner's hardware: this is the broker and owner's
hardware modes; "no restrictions", environments' secrets and OIDC on queued
jobs are not built.

Threats, and the test for each:

- A pull request from a fork reads a secret. A fork's job is given none
  (`secrets_stay_the_owners_and_follow_their_repository`), and the box's
  client refuses fork input with secrets.
- A stranger's box is given one. A job that reads secrets is never carried as
  a public job, and the client sends secret material only to the owner's
  hardware (`sender_tests`).
- A branch other than the ones a secret is held to reads it, or a tag or
  pull request with a branch's name does: the same storage test.
- A secret reaches a box in the clear outside a job: records are only in
  private storage, checked for the value in every box file by the same test.
- A job names a secret it was not meant to have: it gets only the names its
  text reads, not the repository's others
  (`a_job_reads_only_the_secrets_it_names`). Whoever can push a workflow to
  an allowed branch can read its secrets, as on GitHub.
- A secret leaves in a log, an output, a summary or an artifact: the guest
  masks the log as it is written and the device again before storing it; an
  output holding one is not passed on; artifacts and summaries holding one
  as written are not kept. A job that encodes a secret gets past this, as on
  GitHub.

## Logs

- Public repositories' logs are public, secrets masked. Anyone with Write
  can delete a run's log.
- Private repositories' logs are encrypted like the repository.
- Logs are stored in storage, and shown live while a job runs.
- Nothing expires; logs and artifacts count against the repository owner's
  storage.

## Artifacts and caches

- Kept in storage: public repositories' in the clear, private ones
  encrypted. They count against the repository owner's storage.
- No expiry and no size caps are imposed. Expiry and cleanup are settings a
  member may turn on, nothing more.
- One protection: a pull request's cache can never overwrite the default
  branch's cache, as on GitHub.
- GitHub's lookup: the run's own ref's caches, then its base branch's, then
  the default branch's; the exact key, then each restore key as a prefix,
  newest first, same version. A run saves only into its own ref's; into the
  default branch's only a trusted default-branch run, never a fork or a
  pull request (`pull_request_target` included). Saved entries never
  change.

## Runner images

- One image library for runners and remote computers (images.md, proposed
  2026-12-15): the format, sources, visibility, building and migration of
  the images below are there.
- First class: members edit them and make their own, both per-job containers
  and whole machine images, published as packages (Packages). A private
  image runs only on its owner's hardware.
- Built from GitHub's runner-images recipes (MIT), so `ubuntu-latest`,
  `windows-latest` and `macos-latest` jobs find the same tools.
- A NixOS image beside them.
- The Commonty repository gets its own Commonty image.
- Android: an emulator image (Linux, the Android SDK, KVM), and real phones
  plugged into a member's machine as runner devices, for that member's own
  jobs only, for now.
- How a box gets them (decided 2026-12-07): runner images belong in the OS
  release, published through Commonty's own releases (Git releases in
  storage, which have no 2 GiB file limit), once the OS release moves onto
  Commonty. Until then each box builds its own (boxes do not share builds):
  `commonty-ci-images` (`os/services/ci/images.nix`) builds the images the
  box's facts name (`ci.images` in `fleet/boxes/<box>.json`) at idle
  priority under a CPU and memory cap, every six hours and after each boot,
  never failing the unit (a box building is not unhealthy). It builds one
  only if a quarter of the disk stays free.
- Images are built from their own pinned revision
  (`core/ci/images/pin.json`), not the OS release's, so a release that
  leaves the images alone rebuilds none; the pin moves when an image recipe
  or the guest changes. A host runs guests older than itself, so what they
  exchange (the guest request with the signed input and assignment inside,
  and the output) is the guest protocol (`GUEST_PROTOCOL`): a change to it
  fails `tests/guest_protocol.rs` until the number is bumped and the pin
  moved, and an image whose guest speaks another protocol than its host is
  not used. A release whose pin and executor disagree does not evaluate.
- A job names its image by label (`runs-on`: `commonty`, `ubuntu-slim`,
  the input's `target.image`): the box runs its current image for that
  label, chosen once when the attempt starts, and the output (the signed
  result) names the image's SHA-256 (`Output.image`, guest protocol 2). A
  job may instead pin one image by its SHA-256; then only a box with
  exactly that image takes it, and the output must name it.
- An image's version before the current one stays (marked `previous` in
  the catalog) until the next is ready, so a job that took it still finds
  it; a label never picks it. The one before that is freed.
- The catalog (`/var/lib/commonty-ci-installed/images.json`, read by the
  executor and the agent) is keyed by each image file's SHA-256 and records
  its source: `built` (revision and attribute) or `release` (tag and file).
  An image is in it only once its hash is taken from the finished file; a
  job whose image is not there waits (the agent leaves its notice), never
  runs on another. Fetching signed, hash-pinned images from a Commonty
  release is a new source, nothing else.
- Builds are not yet bit-for-bit the same on two boxes: the same image
  store path can hash differently on two boxes. NixOS's disk-image
  builder (deterministic mode, already on) fixes the file system's UUID
  and last-check time but not mkfs's random directory hash seed, the times
  cptofs and the build VM's mount give files, the Nix database's
  registration times, or the boot loader's install times. A box's own
  catalog names its own files, so this costs nothing until images are
  published once for every box.
- The full Ubuntu image (`ubuntu-latest`, `ubuntu-24.04`;
  `core/ci/images/ubuntu-full`) is GitHub's own build of ubuntu-24.04:
  runner-images' Packer template and its install scripts, unchanged, at a
  pinned tag (`source.json`), on Canonical's dated Ubuntu 24.04 cloud image,
  in a VM booted with systemd as Packer's is. The internet those scripts
  reach is a lock: `record.sh` runs the build once with the internet through
  `replay.py`, which keeps every request and response; `lock.py` turns that
  into `lock.json`. Inside the Nix build the VM resolves every name to
  `replay.py`, which answers from the lock alone, behind a CA made for the
  stage whose key is never written and which the guest drops again. A body
  is fetched again from where it came, checked by its SHA-256, only when
  that URL always gives the same bytes (a dated snapshot, a versioned
  release file, a package version, a registry blob by digest; the Ubuntu
  archive's files from the snapshot of the moment they were fetched);
  everything else (API answers, moving links such as aka.ms or `latest`,
  indexes, git packs) comes from one bundle, published once and pinned by
  its hash in the lock. An OData page past one recorded empty (PowerShell
  Gallery's paging, whose look-ahead depends on timing) is answered with
  that empty page, as the gallery would answer it. Any other request the
  recording never saw is answered 404 and listed with the stage's results
  (telemetry posts so far). The disk is a chain of qcow2 layers,
  one per stage of the template (`plan.sh`), each compressed and over the
  one before, so a change late in the template rebuilds only the stages
  from there; the last stage is ours (`commonty.sh`): the executor's guest
  side and the engine as their Nix closure, run by Ubuntu's systemd, steps
  run as `runner` (uid 1001, passwordless sudo, docker) with the image's
  `/etc/environment`, cloud-init off, the build's user, unit and CA gone.
  Its disk is 90 GiB (GitHub's tools take about 70); a box offers it only
  when it gives 5 GiB to build in (a 3.5 GiB VM with swap; `images.nix`
  asserts it). Building
  it downloads about 15.5 GiB from where each file came and the 1.3 GiB
  bundle (published as the `ci-inputs-ubuntu-full-20261208` release
  asset), and its layers take about 25 GiB. `ci-image-replay` checks the record, lock and replay
  path offline; `ci-vm-ubuntu-full` runs the VM test's job in it through
  the executor (its store on a data disk). The slim image
  keeps the `ubuntu-slim` label.
- The full image's test need not build GitHub's stages each time. Every
  stage but ours, flattened into one disk, may be published once as release
  assets in parts and pinned in `core/ci/images/ubuntu-full/stored.json`;
  the test then downloads it, checks each part and the whole against those
  hashes, and builds only our stage over it. It is used only while GitHub's
  last stage is the very derivation the disk was made from, so a change to
  the recipe, the lock, the replay or nixpkgs builds from the recipe again.
  A box never reads it: `ci-image-ubuntu-full` builds every stage.
  `core/ci/images/ubuntu-full/stored.sh make <dir>` (on a machine with KVM)
  writes the parts and `stored.json` and prints the command that publishes
  them; `stored.sh check` builds the recipe and compares. The build is not
  expected to be the same bytes twice (a booted VM writes times and random
  seeds into the disk), so what it holds them to is the software report
  GitHub's stages write. Nothing is published yet, so the test builds every
  stage.
  Threats, each with its test (`vm-builds`, `.github/tests`):
  - a changed or swapped asset: a fixed-output fetch and the whole disk's
    hash, both from the reviewed commit;
  - a disk that no longer matches the recipe: not used (stale pin);
  - a stored disk reaching a box: the box's image never reads it;
  - a box offered an image whose test never passed: os.yml's pin check
    (`gate.py check`, and the image's own test, by hand on main at the pin)
    fails `os-required`.
- The full image, tried with real workflows (`tests/ci/ubuntu-full-workflows.sh`,
  2026-12-08): sindresorhus/slugify (setup-node, Node 26 and 22), spf13/cobra
  (`lic-headers`: docker run), google/gson (setup-java, Maven, JDK 11 to 25)
  and rack/rack (setup-ruby, every Ruby from 2.7 to head, JRuby, TruffleRuby)
  pass; pallets/markupsafe fails on the engine, not the image: wrkflw's
  emulation runs no `setup-*` action it does not know (astral-sh/setup-uv),
  so `uv` is not there. Where it differs from GitHub's:
  - the recipe is runner-images' `main` at a pinned commit, not a release
    tag: GitHub's scripts take the newest Swift, Kotlin and the rest when
    they run, so an older tag no longer builds (Kotlin's latest release
    broke 20261129's script; fixed on `main`);
  - SSH host keys (`ssh-keyscan` in install-git.sh) are the ones taken when
    the lock was recorded (`known_hosts`): SSH cannot be replayed;
  - the build VM's disk is on SCSI as Azure's are (GitHub's tests look for
    `sd*`); a job's disk is virtio (`vda`);
  - no cloud-init at boot (no cloud to ask), no Azure agent, the hostname
    `runnervm`;
  - a job's VM has the memory and cores the box gives it (GitHub: 4 cores,
    16 GiB), and what it writes is the job's scratch;
  - steps run as `runner` with `HOME=/home/runner` and the image's
    `/etc/environment`, through the engine (wrkflw), not GitHub's runner:
    its walls (Engine) apply, and a job asking for another OS in its matrix
    is refused rather than run as Linux.
- `ubuntu-24.04` and `ubuntu-latest` ask for the full image, which no box
  declares (120 GiB to build). The slim one stands in: on the owner's own
  boxes when none free carries the full image, and for public jobs always.
  A job that needs the full image asks for `ubuntu-full`. So that this
  repository's jobs run on the stand-in, it also carries the Android NDK the
  app is built with (at `ANDROID_NDK_LATEST_HOME`) and the guest's Nix, on
  the steps' PATH through the guest's daemon. The slim image is
  declared per box (`fleet/boxes/*.json`), pinned (`images/pin.json`) and
  rebuilt from dated snapshots when the pin moves.
- `windows-lean` (David's decision, 2026-12-11): every box that can run
  Windows VMs builds it, never by hand. The release gives it to an x86 box
  with the memory for its build (7 GiB) and 4 GiB beside it
  (`os/services/ci/capability.nix`); the build on the box checks the rest,
  KVM with VMX or SVM and the licence in its firmware (MSDM), and a quarter
  of the pool free once it is in. Image builds take a quarter of the box's
  memory, 3 to 8 GiB, or what the lean image needs where it is built.

## Actions

- `uses: owner/repo@ref` looks for a Commonty repository first. Anyone
  publishes an action as a repository; a private one is used only by those
  who can read it, and runs only where its repository's jobs may. Not built
  yet: a job's machine cannot fetch another private repository, so a job that
  uses one's action, itself or through an action of its own repository, is
  not sent and fails saying so (`out_of_reach` in `app/git/src/ci.rs`).
- Our own core actions (`commonty/checkout` and the rest) are on Commonty.
- GitHub's actions are the fallback: on first use one is copied into
  Commonty and pinned to the exact commit, and later updates are shown,
  never taken silently. The copy is a public repository of the member who
  first used it, `github--<owner>--<repo>` (lowercase), with every branch and
  tag that only moved forward and a tag `commonty-pin/<commit>` for each
  commit a lock pins, so a pinned commit stays whatever GitHub does. Only a
  repository GitHub's API calls public to someone signed out is copied (a
  copy is public), fetched with none of the member's git credentials or
  config; a pin by commit id only to a commit the repository's own branches
  or tags reach, never a fork's commit GitHub serves under its name.
- `uses: github.com/owner/repo@ref` names GitHub explicitly.
- Every pin is in the repository's action lock, a signed record: a pin moves
  only by a newer lock naming the commit it replaces (proof 10's rule,
  `visible_change`, per pin `commonty_ci_core::pins::pin_step`, proved).
- In the job's VM the engine clones `https://github.com/<owner>/<repo>.git`
  itself; git's `url.<copy>.insteadOf` sends each pinned action to its
  Commonty copy, and each `uses:` is rewritten to its pinned commit, so the
  unmodified engine runs exactly the locked code.
- GitHub's own actions that talk to github.com are answered by Commonty's
  core actions (`core/ci/actions`): `actions/checkout` is `commonty/checkout`,
  which leaves the job's own commit as the guest checked it out and fetches
  anything else from Commonty Git.

## Checks

- Every job's result is a check record, signed by the machine that ran it,
  naming the commit. Required checks (git.md, Branch protection) count only
  from these.
- A run is assigned before it runs: the controller (for a placed job) or
  the repository owner's device (for one sent to the owner's own box) signs
  which runner runs which repository, commit, workflow, job, run and
  attempt. The runner signs its check carrying that assignment; no other
  machine can sign it, and re-runs are ranked by the assigner's numbers,
  never the runner's. A check counts only by
  `commonty_ci_core::checks::check_counts`, proved on that code
  (`check_needs_assignment`): signed by the assigned runner, the assignment
  from an assigner the reader trusts, the repository and commit its own,
  passed (success, skipped or neutral), and, when the rule asks, not run on
  a machine the pull request's author owns. Per commit and (workflow, name),
  the newest assigned run that holds counts; the fold gives branch
  protection's required checks what they read (git.md, Branch protection's
  `CheckRun`: name, workflow, passed, authors_machine).
- Branch protection reads the checks held for the pull request's newest
  head commit (`commonty_git::checks::Held`, on the device and on the box
  alike: both signatures hold, the assigner one of the owner's devices),
  only when the push lands exactly what they checked (the head, or a merge
  or squash with the head's tree on the head or the base), and only runs of
  workflow files the base branch has as it has them, so a pull request
  cannot bring its own workflow to stand for a required one
  (`protect::judged_runs`); every run of a required name must pass;
  `commonty git checks <repo> <commit>` shows them and what the required
  checks read. Who owns each runner is never recorded (accounts.md,
  Ownership and moderation): for a pull request, the author's device asks
  the controller "is runner B owned by author X" (`runner-owner`), which
  answers from the keyed tag beside the box, signed, keeping nothing and
  saying that one fact; the device keeps the statement beside the checks
  (`owners/`), and every reader verifies it against the fleet's pinned
  controller key. A runner with no statement, or one older than the run, is
  taken as the author's, so the rule "a machine the author doesn't own"
  fails closed. A requester asks at most 120 such questions an hour.
- Required-check provenance: a per-rule setting, "checks must run on a
  machine the pull request's author doesn't own". Off by default: many
  setups have only the author's own machines.

## Releases

- Commonty Releases, now: a signed tag, notes and files, like GitHub's.
- Files are kept in storage as large files are (git.md, Large files): in the
  clear on every box for a public repository, encrypted for a private one.
- A public release built on other people's boxes counts only when two or
  more unrelated boxes built identical files.
- A release is a signed record (`core/ci/workflow/src/release.rs`): tag,
  its commit, name, notes, draft and prerelease, and its files by SHA-256;
  the newest record of a tag counts, deleting one is a record too.
  Unrelated boxes are boxes of different owners in different homes; the
  owner's own build counts by itself.
- On its page the owner makes a release or a draft, changes its name, notes
  and pre-release mark, and adds and takes out files. Which files is asked by
  the system's own dialog, opened by the app: the window names none. They are
  stored beside whatever else goes on, and only then named in the release. A
  file taken out is deleted unless a release, a run, a package or a commit
  names it too; that is looked up before anything is written.
- A draft is shown to its owner only: no page and no address of the site gives
  it. A public repository's draft, record and files, is in the owner's
  storage, encrypted, and no box can read it. Publishing copies the files into
  the clear, then writes the public record, then deletes the draft's; making a
  release a draft again goes the other way and purges the files from the
  boxes. A power cut between leaves the old one or the new one, never neither.
  Drafts stay behind when a repository goes public.
- No file goes while a record of the repository cannot be read, in either place:
  it may be the only one that names it. Deleting a release or taking a file out
  then changes nothing and says why; publishing and adding go on, and what was
  left goes at a later change.
- Addresses that stay, for a public repository: `/<owner>/<repo>/releases/
  download/<tag>/<file>`, and `/releases/latest/download/<file>` for the
  newest release that is neither a draft nor a pre-release (`/releases/latest`
  leads to it), as on GitHub.

## Packages

- A registry for npm, PyPI, containers and crates, mostly for private
  packages.
- Public packages are served by boxes to anyone; private ones are encrypted
  and read by those with Read on them (accounts.md, Access).
- Runner images are packages.

## Deploys

- Anywhere outside Commonty: with the repository's or environment's
  secrets, or OIDC tokens (Secrets).
- Deploys run only on the owner's hardware (Where jobs run).

## Later

- Web hosting, as its own service: closer to Vercel than to static Pages
  (dynamic sites, previews per pull request).
- Guests: accounts made without an invite, who open issues and pull
  requests (git.md, Collaboration).

## Placement

- Services declare what they need again: a fresh "needs" file per service
  (CPU, memory, disk, devices such as KVM or a phone), not copied from the
  old system. Needs also include entitlements and protected credential
  references, such as an authorized Windows runner and its product key;
  never the key itself. The extensible requirement model and placement
  design are in [control-plane.md](control-plane.md).
- Preserve running jobs during ordinary load changes and rebalancing.
  Control admission and queue/place new jobs elsewhere before interrupting
  any work. Resource-pressure interruption is an emergency measure only;
  frequent interruptions are a capacity-planning failure (control-plane.md,
  Capacity and running jobs). Explicit cancellation and bans are separate.
- Each event gets a stable id from its trigger and workflow revision.
  Number attempts and deduplicate result acceptance. Apply the retry,
  resource-reservation and commit rules in
  [control-plane-protocol.md](control-plane-protocol.md). Safe work retries
  automatically when a box disappears; private work remains on the user's
  own hardware or queues. A controller outage does not kill running jobs.
  Leases alone guarantee neither one physical execution nor exactly-once
  external effects; unknown non-repeatable outcomes wait for reconciliation.

## Open

- The exact unit of the 1k allowance (assumed minutes a month).
- Windows runner licensing, a decided risk, not a blocker: the Windows 11
  OEM terms allow "one instance ... on one device, whether that device is
  physical or virtual", but Microsoft's virtual-desktop guidance says OEM
  licences "typically" lack virtualization rights. We read the terms as
  allowing one VM at a time on the same licensed machine, for its owner and
  members licensed for the same or a higher edition (Where jobs run).
- Which machines count as an organisation's own hardware.
- Caches written on other people's boxes: whether jobs on the owner's
  hardware, with secrets, use them.

## Pull request checks of this repository

The rule (David, 2026-12-24): a test runs when what it reads changed, once,
wherever that was. Everything below follows from it, in one script,
`.github/changes.py`, which each workflow's first job asks what to run.

Six workflows gate main: `app`, `os`, `proofs`, `deps`, `storage`, `vm`. Each
runs in one of three ways:

- **a queue run**, on `queue/<n>` with a `base`: asks for what differs from
  the main it is built on;
- **a complete run**, started by hand without a base: asks for everything. A
  release needs one of its commit (repository-ci.md, The gate);
- **a cache run**, on main after a merge or on the daily schedule: tests
  nothing and builds the caches later runs restore.

What is asked for and already passed is left out. A job, a crate, a section of
the walk or a VM test does not run when its newest result, in a dispatched run
of this repository in the last seven days, is a pass and nothing it reads
differs between that commit and this one. Queue, branch or main makes no
difference. GitHub's own record of the runs is the only evidence: nothing is
stored, so nothing can be forged but by who may already push here. A run of a
fork or a pull request never counts. Any doubt runs the test: a commit GitHub
no longer gives, an answer it does not give, a changed `changes.py` or
`units.py` (but for a VM test, whose machines' hash decides).

What a job reads is in `changes.py`: for a crate its folder, the crates it is
built from, the files it names outside its folder (`units.py`, `ALSO_READ`),
the lock, the toolchain and its workflow. What
a VM test reads is under VM tests of this repository. A moved pin of a plain source (`flake = false`)
starts only the VM tests whose Nix files name it (`repinned`); any other
change to `flake.nix` or `flake.lock` starts all but the long ones.

### The flake's checks

`checks` evaluates every check of the flake that is no VM test (`CHECKS`,
`.github/nixchecks.py`) and builds those whose derivation is not on main's
record of what passed. Two machines do it side by side (`PARTS`): the Workers with buckets, Projects and the app's states; and all others, every new
check among them. Cold, one machine took an hour, most of it our own crates, which
each of these checks builds with features of its own. Friends whole, a job of its own, takes its test
program from `testPrograms` (`core/rust.nix`): our crates quickly made and once each,
the outside ones as they ship; the released storage beside today's, and the box's
image scripts, take their programs from `quick` (the same file), made the same way. The AI engine's C++ is a build of its own (`engine`,
the same file), which each build of its crate links, the shipped one too. A derivation's name is a hash of all it is made from, so
no list says which files a check reads. A green run leaves the names of what it
built itself as an artifact a part. After a merge `passed.yml` adds them to the
record, a cache only main writes, for a run of this repository's `os.yml` that
was dispatched and green, whose commits are all on main (its merges may add
nothing of their own), and whose `os.yml` and `nixchecks.py` are main's. It
builds nothing. A run without a record, or with a check that does not evaluate,
builds all; so does a complete run, whatever the record says. As with every
earlier pass, who may already push here could forge one, by a planted cache of
their branch too.

In the last of the three, beside the building, run the scripts' own tests; the one that
evaluates every check runs for a change to what an evaluation reads or to
`.github`; the disk keys' power cuts for one to
`os/base/disks`, `tests/disks` or `.github` (`STEPS`, `changes.py`).

A run of `app` started by hand for one system (`only`: `windows`, `linux` or
`android`, with a `base` for what a change reaches) plans that system's jobs
alone, passed before or not. It is titled `app by hand only <system>`, and is
proof for nobody: not the queue, the release gate, or a later run. What lands
needs a green run titled `app queue/base <main>`.

A run started by hand for one VM test (`check`) is titled `vm by hand
<name>`. The Android emulators' checks (`android-vm`, `android-tv-vm`) run only
this way, until they have passed on a hosted runner. It is no complete run, so the release gate does not take it for one;
its test counts as an earlier pass like any other. The full Ubuntu image's (`ci-vm-ubuntu-full`) is the one exception: its
50 minutes run only for a change to what the image is made from, never in a
complete run, and a pass by hand on main at the images' pin is what lets a box
offer it (os.yml, `boxes`).

What only a complete run tests, and the queue does not:

- the Intel Mac: it shares the other Mac's code;
- Windows for a change with no code for one system: of a Rust file the
  top-level items it alters count, and the app's configuration, its start test
  and its locked test always do (`platform_change`);
- the Mac for a change that alters no code for a Mac (`mac_change`): items and
  a manifest's tables that name it, and a file named for it. Main's own run
  finds the rest, next;
- the long VM tests (`LONG`), unless their own files
  change;
- VM tests of other services than the change's (`AREAS`). For a path not in it
  the plan reads which crates the boxes and the tests' machines are built from
  (`boxes`): a crate in none of them starts nothing, one that is in some starts
  the tests of what is built from it, and a path it cannot place starts every
  test whose machines it alters. The lock and the workspace's manifest count for
  the box's crates whose own packages changed (`shared`).

A fault only they show is found before the release and not before the merge.

The Mac tests main's newest tip in a run of its own, `app the Mac on main`,
which every run for main after a merge starts (`mac` in `app.yml`). There is
never more than one: one under way ends, and of those that wait only the newest
stays. It holds up no landing. It tests what no green run of the Mac's has
tested on the same files, and its pass counts for that one job in later runs,
the complete run too, so a release still needs the Mac green on its very
files. A red one is seen on main's commit and mended there. By hand:
`gh workflow run app.yml --ref main -f macs=true`.

Every gate job (`app-required`, `os-required`, `proofs-required`,
`cargo-deny`, `storage-required`, `vm-required`) passes when the plan passed
and no job failed or was cancelled; a skipped job is one the plan left out.
But for `cargo-deny`, which is the test itself, a gate job runs only to say
what is wrong, and fails. Where all passed it is skipped, and the run ends
without waiting for one more machine; so it is the run that says it passed
(`success`), and a skipped gate counts only in such a run: a cancelled run
skips it too.
No workflow listens to pull requests but the label's, so a push to one starts
nothing, and a pull request from outside starts nothing at all. No workflow
uses `pull_request_target` or a runner of ours. `.github/tests` holds these.

```
job                    tests
app  linux             every crate's tests and clippy but storage's
     walk              the window driven, by section, on up to five machines
     platforms         the app's crates on Windows; on the Mac for its own code
     platforms-lint    Windows' clippy
     mac               starts the Mac's run of main's newest tip
     android           the app and its key store, built for Android
os   checks            the flake's checks but the VM tests, the workflows' own
                       tests, every box's evaluation
     engine            every job here planned by the pinned CI engine
     friends           two members and the users Worker over a made-up month
     ci-windows        core/ci's Windows crates, checked
storage tests          storage, transport and network, in both builds
proofs current, models, code
deps cargo-deny
vm   changes           which VM tests have not passed as they are
     vm (<tests>)      those, on at most twelve machines
package                the app's packages (not a gate; see Packages)
```

### Packages

`package.yml` builds the app's packages for one system from a commit alone and
reads no cache. A release asks for one run a system beside the complete run
(`.github/release/gate.py start --app`), so all are built at once and nothing
waits for another. No other run bundles anything. To try a change to
packaging, dispatch it on the branch; only a run on main can be signed.

Tauri's command is its project's own release file, pinned in the workflow by
version and SHA-256. The hashes are those GitHub records for the assets of
`tauri-cli-v<version>`; raise both together.

### A job without a machine

GitHub sometimes gives a job no runner and cancels it after 15 minutes. That
is no result. The queue asks for its own again; `again.yml` does so for runs
on main, up to six attempts, and only when every failed job of the run is one
GitHub says was "not acquired by Runner". A job that had a machine is never
run again by itself: a flaky test is a bug.

### apt

Every install goes through `.github/apt-install.sh`: a silent connection is
dropped after 15 s, an attempt after 2 min, and the next takes Ubuntu's main
archive first. The app's Linux jobs keep the `.deb` files
(`.github/actions/apt`); apt gets only those whose SHA-256 is the signed
index's.

### Caches from main

- Only cache runs write caches, and every run reads main's newest. Packages
  read none.
- One cargo cache a job and system (`.github/actions/cargo-cache`):
  `linux-test`, `platforms`, `android`. Its key ends in a hash of the Rust
  sources, so a merge that changed no Rust builds nothing. It holds the whole
  target folder without incremental state and the tests' executables: a run
  tests what changed, and links that again.
- Main builds on its last cache while the outside crates, the profiles and the
  toolchain are the same, and from nothing when one of them changed. Where only
  a line about our own crates in `Cargo.lock` or `Cargo.toml` did, our own are
  built afresh and the outside ones kept.
- After a merge Linux's, Android's and Windows' are built. The Mac's is kept by
  its own run of main's tip; the Intel Mac's, which only a complete run reads,
  is built once a day.
- Cargo decides by file times and a checkout makes every file new, so the
  restore gives each file the time its content first came to the cache
  (`cache.py`, kept beside it). A crate built before that is built again,
  whichever run built it; only what a change touches, and what stands on it.
- **A page is never tested in a window of other Rust than its head's.** No
  finished window is handed from one run to another, so none can be of another
  commit. Each run links its own, from its checkout: cargo takes a crate from
  main's build only if every file it was made of has the content the head has,
  and builds it otherwise. A change to pages alone, on main's newest Rust,
  compiles the window's crate and nothing else: 18 s, where a finished window
  would save no more than that. On a base main has moved on from, the crates
  that differ are built too. `test_cache.py` (`Window`) holds it with cargo itself:
  other pages, other Rust and older Rust on main's build. The pages are no part
  of the key, so a merge of pages alone makes main build nothing.
- The program that draws a STEP file is no crate of the workspace, so what
  it is built on has a cache of its own (139 MB). The program itself is
  compiled and tried in every run that tests it: 7 s, 449 s without the cache.
- GitHub keeps 10 GB and drops the least used. Each entry has a budget
  (`cache.py`, `BUDGET`), under 9 GB together, and the `caches` job, the only
  one that may delete any, drops what was replaced.
- Storage keeps its dependencies, proofs their Lean builds.

### One build a job

A job chooses its packages once (`.github/app-build.sh`), so cargo works out
one set of features and nothing is built twice; every build of the app's
jobs is in the tests' profile, or our crates are compiled again for the other.
The app's jobs take every
outside crate's features from the whole workspace (`.github/actions/cargo-unify`,
Cargo's `feature-unification`, which needs a pinned nightly cargo driving the
stable rustc). That rustc is the one `rust-toolchain.toml` names, for every job
and on everybody's own computer (`.github/actions/rust`), so a lint says the
same in both places. Raising it is a commit of its own; the phone app's build
has its own (`app/android.nix`). What ships is built by stable cargo alone, with each package's
own features. `.github/test-run.py` runs four test binaries at a time, the
longest first, so a test keeps to folders and ports of its own. The folders
are in memory where 4 GB are free: the tests waited mostly for the disk.
Windows and the Macs run two at a time: Windows' folders are on the build's
drive, the Macs' where the system puts them.

The walk's machines share one build (`walk-build` in `app.yml`), handed over as
an archive of the five programs the walk runs. A walk of one machine builds for
itself, which is sooner than waiting for another job. The Linux tests build
their own: they link the crates, not only the programs.

### Debug information and optimisation

`Cargo.toml`'s dev profile, which tests inherit: our crates keep line tables
only, dependencies carry no debug information and are built at opt-level 1,
except the ciphers, hashes, codecs and the like listed there. The profiles
that ship are not touched by it.

A crate's `tests/*.rs` are compiled without optimisation on every system
(`.github/test-rustc.rs`): it was over half of their build, and they run as
long as before, their time being that of the code under test.

In tests the crates under `app/` are not optimised either, those under `core/` are:
the app and its tests build in 6 minutes instead of 11 on four processors, and
the 2,256 tests take as long as before (338 s, 326 s before). With `core/` not
optimised too, tests that hold the app to a time go red.

## Merge queue of this repository

GitHub's own merge queue is for organisations, so this one is ours:
`.github/queue.py`, run by `queue.yml`, tested by `tests/ci/queue.sh`.

```
gh pr edit <n> --add-label queue
python3 .github/queue.py status        # the queue, from a checkout
```

A pull request is merged when its turn passes, or labelled `queue-failed` with
a comment linking what failed. Fix it and add `queue` again.

- Order is when `queue` was added. One pull request is tested at a time
  (`QUEUE_DEPTH`): merged onto main as it is, on the branch `queue/<n>`, where
  the six workflows are dispatched with `base` that main.
- One driver at a time, started by the label, by hand or every 15 minutes. It
  keeps no state: the labels, the branches and their runs are all of it.
- It passes when each workflow's run succeeded with its gate job green. A run
  counts only by the id GitHub's dispatch answered with, read back: this
  workflow, branch, commit and base, by the queue's own identity.
- The first job that had a machine and failed decides: the other runs are
  stopped, the pull request goes out, the next starts. Nothing that failed is
  retried. A cancelled run with no failed job is asked for again.
- A push to a queued pull request takes it out. Main moved by anything but the
  queue builds the combination again.
- Before a merge, main merged with the tested head must be the tree that was
  tested; after it, main must have that tree, or the queue stops at the branch
  `queue/stop` until someone looked and deleted it.
- After the last merge the driver dispatches the cache runs, since a merge by
  GitHub's token starts no push runs.

Agents open pull requests as drafts, push freely, and queue one when it is
finished: complete, its tests passing locally, its security review clean.

Before a group is cut by hand, `python3 .github/merges.py [<pull request>]...`
says in seconds which heads no longer merge with main as it is now, and in which
files. Without numbers it looks at every open pull request to main that is no
draft.

### How a merge is allowed

Main requires one check, `queue-tested`, from GitHub Actions. The driver sets
it on a pull request's head only just before merging it, after the comparison
above, and turns it red if the merge then fails. It is a commit status: a
check run would be filed in a suite protection may not read.

### Tokens and threat model

The repository's default workflow token is read-only.

```
gated workflows   contents: read; their changes job also actions: read
app.yml caches    actions: write, on main's cache runs only
package.yml       contents: read, no secret
again.yml         actions: write, checks: read; checks nothing out
queue.yml         its one job: contents, pull-requests, issues, actions,
                  checks and statuses write; optional QUEUE_TOKEN secret
queue-label.yml   actions: write, no secret
```

- The driver is always main's copy. It reads pull requests with git alone and
  runs nothing of theirs. It queues only the owner's own pull requests from
  this repository's branches; a fork's code never reaches a queue branch, a
  token or a cache main reads.
- `again.yml` runs main's copy too, and only for runs on main.
- GitHub's token may not merge a change to `.github/workflows`. With a
  `QUEUE_TOKEN` secret (this repository only: contents, pull requests,
  workflows) the queue takes those too; without it, it says so and the owner
  merges them.
- What a branch of this repository can do, in plain sight in its own diff:
  change its workflows so that they pass. A pass counts on another commit only
  where the workflow and everything the job reads are the same, so a changed
  one vouches for nothing on main. Who may push here can still post a green
  `queue-tested` from a workflow of theirs; closing that takes a GitHub App of
  our own, whose key only main can reach.

## VM tests of this repository

The run's first job looks up which tests have to run (`changes.py`, then
`.github/vm-plan.py share`), and only those get a machine:

1. By Git alone: a test whose newest result is a pass is left out when nothing
   a VM test can be made from differs since. What none is made from is worked
   out from the crates and the Nix files (`unread`, `changes.py`): the app but
   for the public Git page, the crates of no box, notes. Where nothing else
   changed, the run ends here.
2. By hash: the others are evaluated, side by side, in a tree without the files
   taken for unread, so a test that reads one fails there and is never passed
   over. One whose machines have a hash that passed, or that a change leaves
   as they were, is left out.

What is left shares at most twelve machines, as few as let the run end soon,
by the seconds and builds of `.github/vm-times.json`. A machine builds what its
tests need once and runs them one after another, each in VMs of its own and
away from the network. Each is a step of the job, named for the test and the
hash of its machines: GitHub's record of that step is its result, whatever its
neighbours do. A test whose cases need nothing of each other lists them
(`parts`): each is a step of its own.

No job takes anything another one built, but some slow parts: three that only
`flake.lock` changes (the ZFS module, the boot signer, the secrets' reader:
`tests/kept.nix`), which main keeps in its cache by store path (`kept.yml`), as
it does the outside crates of the flake's checks, each a derivation of its own,
the AI engine's C and C++, which few of the changes to its crates touch, and
the ONNX Runtime of the translator's library for phones.
All on GitHub's own runners; what they need of one is in
[repository-ci.md](repository-ci.md), VM tests.

## Units and their promises

A unit is a crate of the workspace. The app is split the same way: the window
(`app/tauri`) wires together the device (`app/device`) and one crate a
service, which adds to the device through an extension trait.

A unit's promises are its public API and its contract tests:

- `api.txt` beside its `Cargo.toml`: every public item, one a line, written
  from the source by `.github/api.py`. A changed API without its `api.txt`
  fails, so the file is always the code's;
- `tests/contract.rs`: the unit's promises as tests through that API;
- its `Cargo.toml` and `build.rs`.

```
a queued change to                        asks for
a unit's src, not its api.txt             that unit's tests and walk sections
a unit's api.txt, tests/contract*.rs,     that unit and every unit above it
  Cargo.toml or build.rs
app/web/screens/<service>/                the walk's <service> section
app/web/shared/<part>/                    the sections of the screens that load it
other app/web, app/isolation              the whole walk
walk.rs: steps of a section               that section
app.yml: a job                            that job, whole
Cargo.toml, Cargo.lock                    the crates whose outside crates changed,
                                          and every unit above them
anything else in those four files         everything they are read for
rust-toolchain.toml                       everything of the app
*.md                                      nothing
```

A page starts no lint for Android and no build of the app in the linux job: its
audits (`app/core/tests/config.rs`) read the files alone.

An internal change that breaks a dependent is a promise never written down:
the complete run catches it, and the fix is a contract test.

### The walk in sections

The walk (`app/tauri/src/walk.rs`, `--walk`) is a short shell (signing up to
Home, and after the sections, with what they left open, every app with no
network, a lock, an unlock and what is drawn then), `home` (what no section
changes: the help, the offline banner, Friends, "Forgot PIN?") and one section a
service. Each starts from Home, so it holds alone; `NEEDS` names the one that
relies on others (`org` on `settings` and `home`, `games` on `home`). `WALK_SECTIONS=photos,git`
walks the shell and those. Whatever a change walks, `home` is walked too, once.
`units.py` says which sections a unit or a page has (`WALKED`, `SCREENS`) and
splits them over as few machines as each stay under seven minutes, five at most
(`shards`); each walks the shell and its share. One app is one machine, which
builds for itself: more would first wait for another to build. The first,
counted as such, also runs the tests beside the walk: the window that comes
back after its page died or hung, the locked app and a TV always; Developer
settings from end to end (`--agent-test`) when Settings, Files, Git, Photos,
Pages or the agent change, hostile mail (`--frame-test`) when Mail does, both
with whatever every section walks for (`BESIDE`; `test_units.py` holds that a
test asks for every app it opens).

A step is an act in the page and a check of what it must show. It is looked at
when the page is at rest (`walk_look.js`): no call to the app unanswered, no
timer of 1.4 s or less due, nothing moving, two frames drawn. A page that never
rests is looked at from 1.4 s on. A clock that ticked before the act already is
no unrest (the player of a playing film looks after its buffer twice a second), nor
is getting the Map screen ready, once it was. The check must have been false
before the act, or once it began; a check that holds all along proves nothing
of its act, and the step fails. A step for what an act must leave as it is says
why (`still`), and is looked at after 1.4 s, so what must not happen has time
to.

## Required proofs

Targets to prove in Lean, like storage's and git's rules; not yet implemented
or proved. New control-plane code also follows the model/extracted-Rust proof
and integration obligations in control-plane-protocol.md:

1. No private repository, secret, private log, artifact or cache reaches a
   machine its owner does not control, in any mode but "no restrictions".
2. In broker mode a secret never leaves the owner's hardware.
3. Placement: a repository set to its own devices never runs elsewhere; no
   account uses more than its allowance on other boxes; past it, jobs run on
   its own hardware.
4. A job's token opens nothing but its own job, and nothing after it ends.
5. `pull_request` from a fork never gets a secret.
6. One logical event accepts at most one verified result across attempts;
   obsolete attempts cannot commit through a correctly enforcing receiver.
   Physical execution can repeat. External effects need their own enforced
   idempotency/fencing assumptions; no unconditional exactly-once claim.
7. A pull request's cache never replaces the default branch's.
8. A public release from other people's boxes counts only with two or more
   unrelated boxes agreeing byte for byte.
9. A required check counts only from a signed check record on that commit,
   from a machine the rule allows.
10. A pinned action's commit never changes without a visible record.

## Carrying a private job (interface)

Settled 2026-12-07, for the dispatcher and the box agent. A private job goes
from the owner's app to one of the owner's own boxes. Its bytes go through
storage; the control Worker carries only small signed notices naming them.

Bytes, in the owner's space on the owner's boxes, as public Git large files
are kept (parts of 16 MB, each named by its BLAKE3, the whole by its
SHA-256): `ci/objects/<sha256>/<parts>.<i>.<part blake3>`
(`commonty_ci_client::objects`). The app writes:

- the delivery: `commonty_ci_client::private::Deliveries`, the assignment
  (identifiers only) and two `transport::seal(Delivery, ...)`s sealed to the
  box's CI transport key (so only that box opens them): one to stage the
  job, one to start it, each with the owner's start evidence (a permit signed
  with the box's owner key, operation `owner-direct`, standing
  `PERMIT_SECONDS`), the manifest, the source and output keys and secrets
  (`private::prepare`);
- the source: the repository at the commit as a git bundle,
  `commonty_ci_client::blob::seal`ed with the delivery's source key.

The box writes what the attempt made the same way, sealed with the
delivery's output key (`result`, `log`, `artifacts`), in the owner's space on
itself (`commonty-control-agent`'s private jobs; `private-run` does one
without the controller). The app opens them with `private::open_results`. The app reads them, opens them, and stores the run's logs and
artifacts (`commonty_git::ci::store`, Logs above).

Once the run is stored and the job is off the device's list, the app takes the
delivery and the source off the owner's boxes, and the results off the box
that gave them back: that box names its results itself, so no other box is
touched for them. The same goes for a job that failed, was stopped or was
given up, and for a public job on the box it was placed on. A box that does
not answer then keeps its files. A job whose results do not come holds up no
other; when every box of the account answers that it has none, a day after the
box said it was done, the job has failed.

Notices, through the control Worker (`POST /v2/client`, each a signed
`ClientRequest` under a challenge, types in `core/control/worker/src/jobs.rs`):

```
ObjectRef  { oid: sha256 hex, size: u64 }
JobNotice  { job: 64 hex (the job's id), box_key, delivery: ObjectRef,
             source: ObjectRef, sent: u64 }
JobReport  { job, state: "staged" | "running" | "candidate" | "failed",
             outputs: [{ name, object: ObjectRef }], at: u64 }

ci-transport  box key    payload: { info: TransportInfo (the box's CI key,
                         signed by the box), images: [CI image hashes] }
                         -> kept for the box's owner
job-send      owner key  payload: JobNotice -> queued for that box (at most
                         16 waiting, a day each); refused unless the subject
                         is the box's owner key and the box is active
job-take      box key    -> [JobNotice] waiting for this box
job-report    box key    payload: JobReport -> kept for the owner (the
                         newest per job); a job no longer waiting
job-status    owner key  payload: box key -> { transport: TransportInfo?,
                         reports: [JobReport] }
```

The Worker never sees a job's contents, its repository, secrets or outputs,
and keeps no account-to-box list: only the box's owner key (from adding the
box) says whose notices it takes.

## Carrying a public job (interface)

Agreed 2026-12-08 (the design's public placement, never wired before):
a public repository's job without secrets runs on any box within the
account's allowance, mirrored on Carrying a private job: its bytes go
through storage and the controller carries only small notices naming them.
The controller's start permit is the only authority; no owner key is
involved, so a box takes public jobs whether or not it has been claimed.

- Decided on the device: the dispatcher reads the account's minutes left
  from the controller (`allowance`, which the app's sender reads every half
  minute while unlocked and keeps beside the queue for an hour); a job that
  may go anywhere (`runs: any-box`) is a public one. A job with a secret or
  an environment goes only to the owner's own boxes; one with an OIDC token,
  or no runner image, is not sent to any box.
- Submitted by the device: its own key is the subject (the controller takes
  a job only from a device that speaks for the account, and holds the
  permits, notices and approval to it), the Input signed with it, its
  `source` the commit
  (`git:<commit>`, nothing sealed), and the controller's `submit` with the
  job's requirements (its image as a capability) and minutes. The
  controller places it (its public grant) and the placed box's plan carries
  the assignment.
- Started by the controller: the device asks the controller for the two
  permits (`prepare`, then `start`: operation `client-v2`, the controller's
  key and epoch, the public grant only), signs its grant bound to each, and
  seals two Deliveries to the placed box's CI transport key (the box's
  `TransportInfo`, given to the job's subject once the job is placed on
  it). The executor refuses anything but the controller's permit for a job
  staged under no owner (`start::verify`).
- Carried through storage: sealed deliveries are not small (measured
  2026-12-08: 226 KB of hex for a job with no context, against the
  controller's 64 KB requests), so they never go through the controller.
  Every box serves every member's space to that member's devices, so the
  device writes the deliveries object (`commonty_ci_client::objects`, the
  same parts as a private job's) into its own space on the placed box,
  found in its storage catalog by the box's name (`job-placed` gives it).
  It is sealed to that box, so storing it is safe. The
  box reads it from its own store, as it reads a private job's. Byte fields
  are base64 and the delivery does not carry the Input twice (the manifest
  has it), which keeps them smaller, but nothing relies on that.
- The notices, through the control Worker (`POST /v2/client`, as for a
  private job):

```
PublicNotice { job, box_key, space: the submitter's storage space,
               delivery: ObjectRef, repo: the repository's name in that
               space, commit, assignment: the run's check assignment
               signed by the submitter's device, and its event, as JSON
               ({ assignment, event }, Checks), source: the space and
               repository to bundle when another (a pull request's
               fork), sent }

ci-transport  box key      as for a private job, from any box taking part
                           or known to the controller; kept by box for
                           public jobs too
job-placed    subject key  payload: job id -> { assignment, box_key, name,
                           transport, report } once the controller placed
                           it (null before; the report only of that
                           placement and attempt); refused unless the
                           subject submitted the job
job-public    subject key  payload: PublicNotice -> queued for the box the
                           job is placed on (at most 16 waiting, a day
                           each); refused unless the subject submitted
                           that job, it is placed there, and its check
                           assignment names that box, the commit and a
                           repository of the account's name
job-take      box key      payload "public" -> { private: [JobNotice],
                           public: [PublicNotice] }, claimed or not ("null"
                           gives the private list, as before)
job-report    box key      payload: JobReport -> kept for the owner (a
                           private job) or for the job's subject (a public
                           job placed on this box now, kept with that
                           placement and attempt), the newest per job
```

- The source on the box: the box builds the bundle itself, at the Input's
  exact commit, from the repository's records and packs in the
  submitter's space in its own store (every public repository is on every
  box), and only when that commit is reachable from a tip whose record one
  of the space's signing devices signed (`commonty-git-box bundle`, run by
  the box's agent; a repository shared through an access record is not
  bundled yet). The executor stages a `git:` source with no sealed source
  (`local-bundle`), and the guest checks the commit out by its hash, which
  is the source's integrity (guest protocol 3).
- The results: sealed with the delivery's output key, as for a private job,
  written by the box into the submitter's space in its own store, with the
  box's signed check beside them (`check`: the device's assignment, signed
  by the box's key); `job-report` names them. The device reads them from
  that box through storage, opens them (`private::open_results`), stores
  the run (Logs), approves the attempt so the controller charges its
  minutes, and keeps the check (Checks): the device signs the run's
  assignment to the box the controller placed the job on, as it does for a
  job sent to its own box. The box signs a check only when the assignment
  names what it ran: the signed Input's commit, workflow, job and event,
  and the repository it bundled.
- While a job runs, the box's agent asks its own executor every 3 seconds
  whether it has ended (`v2runtime::wait`), so its results go up then and not
  with the agent's next report, up to two minutes later. That costs the
  controller at most one round of the agent's a job.
- A pull request from someone without Write, or from a fork, is dispatched
  with `runs: wait` and no secrets, and is submitted only once someone with
  Write approved that revision (Who may trigger). The owner's app folds the
  repository's records (`commonty_git::pulls`): each open pull request's
  newest revision is dispatched once on its head commit; an approval holds
  only for the content it was given on (a review after the revision was
  posted, the revision's head, base and patch as first seen, no other
  content ever posted under its number: `trigger::approval_holds`, proved
  with the trigger rules as `stranger_runs_only_approved_content`), so code
  pushed again after an approval waits again. A fork's branch is fetched
  from the site into the pull request's own copy and must be exactly the
  revision's head; the box bundles it from the fork's space and signed
  tips. A pull request runs only actions already pinned.

## Built and not yet

Built (`core/ci`, `os/services/ci`):

- The executor: the pinned, unmodified wrkflw engine in a microVM per job,
  its disk encrypted with a key made for the job, network outward only (an
  nftables rule for the CI user), irreversible attempt states, and a drain
  for updates. The `ci-vm` check runs a real job in a nested VM.
- Start permits: a public job runs under the control Worker's permit, which
  admits public code without secrets only; a private job, deploy or secret
  needs a permit signed with the box owner's key, naming the box, its epoch
  and a number the box takes once.
- Public minutes: a counter per account and month in the control Worker,
  reserved when a job is placed, charged wall time when its result is
  accepted.
- Logs and artifacts in storage (`core/git/remote/src/ci.rs`): a run is a
  signed run record (`ci/<id>` beside the repository's tip records) naming
  each output by the SHA-256 of its bytes; the outputs are kept as the
  repository's Git LFS objects are, in the clear on every box for a public
  repository and encrypted in the owner's storage for a private one, so they
  count against the owner's storage and never expire. Every log, public or
  private, has the run's secrets masked on the device before anything leaves
  it (values of 4 characters or more, as GitHub), so anyone with Read sees
  logs, as on GitHub. Deleting a run writes a newer
  record and takes away the outputs nothing else names. Going private, the
  runs go with the repository; going public, they stay private where they
  were (their artifacts were made for the repository's readers then);
  renaming re-signs them. Boxes serve
  a public repository's runs at `/api/v1/repos/<owner>/<repo>/runs`, each
  output only once its bytes checked out. `commonty git runs`, `run-output`
  and `run-delete` reach them through the app.
- Workflows and triggers (`core/ci/workflow`): discovery from the
  repository's folder (`.commonty` by default, `<folder>/workflows/*.yml`),
  every GitHub event's `on:` with its filters, types, cron lines and typed
  dispatch inputs, the `github` context in GitHub's shape for push, tag,
  pull request, workflow_dispatch, schedule, workflow_run and the
  collaboration events, and the plan an event makes: each job, its
  context and its decision (Who may trigger). The job's input carries the
  context, signed; the guest gives it to the engine (Engine, walls). Filter
  matching is bounded: patterns up to 1,024 characters, 256 a list, paths up
  to 4,096, and a work budget per event.

- Secrets and settings (`core/ci/workflow/src/secrets.rs`): sealed,
  signed records and the order they narrow in; the OIDC issuer
  (`core/control/worker/src/oidc.rs`, its routes in the controller), the
  grant the owner's device signs (`core/ci/client/src/oidc.rs`), and the job
  given GitHub's two variables when it carries one (the engine strips
  credential-named variables from remote actions and knows nothing of
  `id-token`: a wall, so they go in the job's own `env:` as an expression
  over the secret).

- Actions, checks and caches (`core/ci/workflow/src/actions.rs`,
  `checks.rs`, `cache.rs`): `uses:` parsed and resolved Commonty first, the
  signed action lock, the rewrite and git redirects the executor applies
  from the job's signed input, `commonty/checkout`; signed check records and
  their fold per commit; GitHub's cache scopes and lookup; runner images by
  label (`images.rs`), with the Commonty image (`core/ci/images/commonty.nix`:
  Nix, Rust, Node, Python and the app's libraries) and the Android emulator
  image (`android.nix`), built by the `ci-image-commonty` and
  `ci-image-android` checks; `ci-vm-commonty` runs the VM test's job in the
  Commonty image. The slim Ubuntu image (`ubuntu.nix`, `ubuntu-slim`)
  is GitHub's ubuntu-slim recipe
  (runner-images, `images/ubuntu-slim`) as an Ubuntu 24.04 root: its apt list
  from a dated Ubuntu snapshot (nixpkgs' `vmTools`), Node 24, gh, yq,
  PowerShell, AzCopy, Bicep and the AWS, Azure and Google Cloud CLIs from
  pinned downloads, a `runner` user with sudo, packed as a squashfs with
  every time zeroed. The NixOS guest mounts it under an overlay and runs the
  engine inside it, so steps see Ubuntu; `ci-image-ubuntu-slim` builds it,
  `ci-ubuntu-root` runs a job in its root that runs each tool, and
  `ci-vm-ubuntu` runs the VM test's job in it, checking the tools are there
  (that job has 1.25 GiB, too little for the cloud CLIs). Left
  out: `p7zip-rar` (multiverse, non-free). None of the three is carried by
  a box yet. Proof 2 is proved (`brokered_home`, and `broker_material_home` for the
  executor's check), 9 (`check_needs_assignment`), and 10
  (`pin_moves_visibly`, `pin_never_dropped`, on `commonty_ci_core::pins`); 7 rests on the proved
  `publish_protected_cache`, and only a pull request's own
  `refs/pull/<n>/head` takes a pull request's (or fork's) cache.

- Releases and caches in storage (`core/git/remote/src/releases.rs`,
  `caches.rs`, on `signed.rs`): signed records beside the repository's,
  files and archives kept as its Git LFS objects, so in the clear on every
  box for a public repository and encrypted for a private one, counted
  against the owner's storage, never expiring unless the owner set a cache
  expiry. A release needs its tag pushed and its files stored first;
  deleting one takes away the files nothing else names, and the tag stays.
  Both move with the repository when it changes visibility or name. Boxes
  serve a public repository's releases at
  `/api/v1/repos/<owner>/<repo>/releases`, each file once its bytes check
  out. The app's Git pages gain Releases (list, notes, download, a release
  on a pushed tag, delete) and Actions (runs with their outputs, the
  owner's caches, delete); `commonty git releases`, `release`,
  `release-download`, `release-delete`, `caches` and `cache-delete`.
- The dispatcher (`core/git/remote/src/dispatch.rs`): after a push the
  device reads the workflows at each pushed ref's commit from its mirror,
  plans the jobs (who may trigger, filters, the context) and writes each as
  a JobSpec to its CI queue (`<app dir>/ci/queue/<job>.json`), for the app's
  job sender (Carrying a private job) to take. Cron lines come due by
  `due_schedules`. Until public placement takes these jobs, they run on the
  owner's own boxes. The run's assignment to the box the sender picks is
  made by `dispatch::assignment` and signed by the device.
- Check records (`core/git/remote/src/checks.rs`): the box signs its check
  (`Check::sign_with`, with its key) carrying the signed assignment; the
  device keeps it beside the repository only when the assignment is its
  account's and both signatures hold, and `checks::required` gives branch
  protection's required checks what they read.
- Pinning actions on the device (`core/git/remote/src/actions.rs`): the
  action lock is a signed record beside the repository's (`actions/`), moving
  with it when it is renamed or changes visibility. After a push every
  `uses:` of the pushed workflows is pinned before the jobs are queued: the
  member's own repository from storage, anyone's public one from the site
  (`git ls-remote`), GitHub's copied in; a workflow whose actions cannot be
  pinned is listed with why and queues nothing. Each JobSpec carries the lock
  signed by the device. Updates are looked for (the ref names another commit
  now) and taken one at a time, only to the commit the person was shown,
  by a newer lock naming the commit it replaces; the commands for taking one and for
  pinning by hand ask in the app first, pinning saying a public copy is made. The app's Actions tab lists the pins (Look for updates, Update,
  Pin an action); `commonty git actions`, `action-updates`, `action-update`
  and `action-add`. A shared repository's actions are pinned by its pushes
  only.
- Carrying a private job (above): the app's side (`ci::private::prepare`,
  `objects`, the app's `run_private_job` and `collect_private_jobs`, which
  store the results as a run), the controller passing notices and reports,
  and the box agent's side (`commonty-control-agent`, its CI key published,
  jobs staged from the store with the executor's `local-store`/`local-read`,
  results sealed back). Tested end to end in `private-ci-vm`: a real nested
  job, the agent under its unit's limits, the store holding only
  ciphertext, a replayed notice refused.
- Packages (`core/git/remote/src/packages.rs`, served by
  `core/git/box/src/registry.rs`): npm, PyPI, cargo and container (OCI)
  packages live in a repository, as GitHub's linked packages do, so Read on
  the repository reads them. Each version is a signed record beside the
  repository's (`packages/`), its files kept as its Git LFS objects: in the
  clear on every box for a public repository, encrypted for a private one,
  counted against the owner's storage, never expiring; they move with the
  repository when it changes visibility or name. What a stock client needs
  beside the files is worked out on the device from the file itself (npm's
  version manifest, the crate's index line, the image's manifests) and
  signed into the record. An npm or crate version, or a PyPI file, never
  changes once published; an image's tag moves. Boxes serve a public
  repository's packages to stock clients, read only and anonymous
  (registry URLs under `/api/packages/<owner>/<repo>/`: `npm/`,
  `pypi/simple/`, `sparse+.../cargo/`, and images at
  `<host>/<owner>/<repo>/<image>:<tag>` through `/v2/`), each file only
  once its bytes checked out; `core/git/box/tests/packages.rs` installs
  with stock npm, pip, cargo and skopeo. `commonty git packages`,
  `package-publish` (an `npm pack` tarball, a wheel or sdist, a `.crate`,
  an OCI image layout's tar), `package-download` and `package-delete`; the
  app's Git pages gain Packages (versions, files, install line, delete).
- Running a repository's workflows on the owner's boxes: jobs that depend on
  jobs, matrices, sizes and labels, secrets, artifacts, summaries, failing at
  once, the cache disk, nested virtualization, and stand-ins for
  `ubuntu-24.04` and GitHub's emulator action (their sections above). Run
  with tests and the pinned engine; not yet on a real box.

Not yet:

- OIDC tokens on queued jobs; stopping a job sent by hand.
- Private jobs on a pinned box: it has no owner key to take a job with
  until it is claimed by its console code.
- A page in the app for sending a private job (the `control` command's
  `runJob` and `collectJobs` do it); deleting a run's log by anyone with
  Write, not just the owner's devices.
- Triggers wired to the records that raise them (the dispatcher);
  publishing the core actions under the `commonty` account (`commonty` is a
  reserved username no one can claim, so the system's own account needs a
  way to be made; until then `actions/checkout` cannot be pinned); boxes signing
  check records with their identity key and storing them beside the
  repository's records; the cache service jobs talk to while they run
  (the store below is the device's side); uploading release files from the
  app's page (the `commonty git release` command does).
- Packages for stock clients on the device: private packages read, and any
  package published, by `npm`, `pip`/`twine`, `cargo` and `docker`
  themselves rather than through `commonty git` (it needs an endpoint on the
  device those clients talk to, and its sign-in: undecided); a job reading
  its owner's private packages; packages not in a repository; runner images
  as packages (Runner images).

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

## Jobs that depend on jobs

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
  ready, one at a time per box. A job that needs a secret, an OIDC token or
  an environment waits in the queue: the sender cannot give those yet.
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
    - Tested on a real box, one level of virtualization (home1, Intel,
      2026-12-09: Windows 11 Home, activated with its own key, the key
      nowhere in the image; the job's steps ran as `runner`, not an
      administrator, read no raw disk and found no key), and on the laptop
      (`ci-vm-windows-disks` keeps a job's disks from the test VM,
      `ci-windows-one-level` runs them on the machine itself and checks the
      output). Not inside the NixOS test VM: QEMU's AHCI crashed there
      (`ahci_commit_buf` on a command already reset, once Windows, slowed
      down by the nesting, reset the port), and once on the busy laptop
      too, so Windows is installed on and given NVMe disks instead.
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
  another job.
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
  box's own addresses, its LAN, the gateway and the metadata address are
  not.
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
- Measured on the laptop (Ryzen, KVM, bare metal, 2026-12-22; medians):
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
- An invalid workflow is listed with why; it stops nothing else.

### Who may trigger

Decided 2026-12-07 (David):

- A pull request from someone without Write on the repository, or from a
  fork, waits until someone with Write approves that revision, and never
  gets a secret, whatever the mode (`pull_request` and
  `pull_request_target` alike).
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

Threats: a box lies that a step failed (it could as well report the job
failed; it changes only its own job's run); another account stops a job
(`job-stop` takes the box owner's proof, as `job-send`); a stopped box's late
result (the job is no longer waited for, and a leg reports once).

Deploy the controller before the app: an older one refuses the `failing`
report and `job-stop`. A box on an older release reports only at the end and
does not stop a job it has taken.

## Caches on the owner's box

Built, for queued jobs on the owner's own boxes. Each job of a repository's
workflows has, for each runner image, a cache disk on the box (`ci.cachesDir`,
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
  store path hashed differently on home1 and home2. NixOS's disk-image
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
  the executor (the laptop, its store on the data disk). The slim image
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
  - a box offered an image whose test never passed: `.github/full-image.py`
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
- What boxes carry now: home1 (i5-7200U) the self-test `nixos`, `commonty`
  and `ubuntu-slim`; home2 (16 GB Ryzen laptop) those, `android` and
  `windows-lean`. Jobs get at most 2 cores and 4 GiB on home1, and 4 cores
  and 8 GiB on home2.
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
  who can read it, and runs only where its repository's jobs may.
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
- How a private job on the owner's box reads the repository while none of
  the owner's devices is online (a schedule at night).
- Caches written on other people's boxes: whether jobs on the owner's
  hardware, with secrets, use them.

## Pull request checks of this repository

Decided 2026-12-09. `app.yml`, `os.yml`, `proofs.yml`, `storage.yml` and
`vm.yml` start on every pull
request and merge, with no path filter. Their `changes` job
(`.github/changes.py`) says which jobs the change needs, and one gate job is
the result of the whole workflow: it passes when every job passed or was
skipped as not needed, so a change a workflow has nothing to do for still gets
a green gate. A run for main needs everything (Linux first, below).
A newer push to a pull request cancels its older run; merges to main, tags and
dispatches are never cancelled. Rust and Lean caches are written by main's
runs only and read by every run. All of them must fit in the 10 GB GitHub
gives the repository, or the least used one is evicted: the Rust caches hold
dependencies built without debug info, and Mathlib comes from its own cache
(`lake exe cache get`), never ours. How the Rust caches work: Caches from
main, below.

Branch protection on main requires checks by name, from any workflow, and a
gate job's check does not exist until the jobs it needs have finished. So
every gate has a name no other job has: when they were all called
`required`, os's gate (done in a minute) made pull requests mergeable while
app's tests still ran, and 20 pull requests from #227 to #284 merged before
app's gate finished, 8 of them with it failing or never running. Main
requires exactly:

```
app-required      app.yml
os-required       os.yml
proofs-required   proofs.yml
cargo-deny        deps.yml
storage-required  storage.yml (added with #271)
vm-required       vm.yml (added with #271)
```

A new workflow that gates main must run on every `pull_request` (never
`on.paths`: a workflow that does not start leaves its required check pending
for good), gate with its own `<workflow>-required` job, and be added to main's
protection in the same window it merges.

The agents share one GitHub API limit (5,000 calls an hour). To wait for a
pull request, ask for all the gates in one call, at most every five minutes:

```
gh api 'repos/David-Bascom05/Commonty/commits/<head-sha>/check-runs?per_page=100' \
  --jq '.check_runs[] | select((.name | endswith("-required")) or .name == "cargo-deny")
        | [.name, .status, .conclusion] | @tsv'
```

### Linux first, and only what a change needs

Decided by David 2026-12-20: "Linux first, and gate tests by what actually
needs to run." Mac runners are few and main requires up-to-date branches, so
every merge restarts every other pull request's run; a Mac or Windows run a
change does not need, or one a Linux failure makes pointless, holds a scarce
runner for nothing.

- Everything at once (David, 2026-12-22: "the rate of development is what
  we need to strive to match"). In `app.yml` Linux's cargo tests (`linux`),
  the walk (`walk`), Android (`android`), Windows and the Macs (`platforms`,
  `platforms-lint`) all start when the changes job ends. The old order, Mac
  and Windows runners only after Linux passed, was for dozens of pull request
  runs competing for them; one run goes at a time now, and waiting for Linux
  cost 23 minutes on every run that needed them.
- A required job that fails ends its run: the `stop` job (`.github/stop.py`)
  looks every 20 seconds and cancels the run, so the Macs are free again.
  GitHub has no way to cancel one job of a run, so all end together. The
  failed job stays failed though the run ends as cancelled, and the merge
  queue reads it as a failure (`tests/ci/queue.sh`, 26); a cancelled run with
  no failed job is asked for again (27). A job GitHub
  never gave a machine does not count, and on main nothing is cancelled, since
  the other jobs still build what later runs restore. A run started by hand
  outside `queue/` with `keep_going` set sees every job to its end (to see
  Linux, Windows, the Macs and every walk at once); the queue never sets it. The job builds nothing;
  its token can cancel runs.
- A queue run runs `platforms` only when `.github/changes.py` says the
  change needs it (`platforms=true`).
- **Main runs no CI, only CD** (David, 2026-12-22): the merge queue tested
  the tree main becomes, and nothing tests it again, after a merge, at night
  or after an admin merge (an accepted blind spot). `os.yml` and `deps.yml`
  have no push trigger. On main `app.yml`, `storage.yml` and `proofs.yml`
  only build the caches the queue's runs read (Caches from main, below):
  `app.yml` builds the tests without running them (`MODE=cache`, `NORUN`),
  runs clippy without `-D warnings`, and runs no walk, no `linux-clean` and
  no bundle check; `storage.yml` and `proofs.yml` run no test, audit or
  coverage. Their gate jobs report only the queue's runs. A queue branch's
  run (`queue/<n>`, with a base and `CHANGES_TREE`) picks its jobs as before;
  tags and dispatches by hand run everything: a dispatch on main with no
  base is a full run, tests and all, not a cache build. Every gated workflow
  refuses a `base` that is not a full commit id (40 lowercase hex digits),
  `vm.yml` too; `vm.yml` has no run on main at all.
  `.github/tests/test_workflows.py` (`MainRunsNoCI`) holds all of this.
- Releases and the Workers' deploy read the queue's runs
  (`.github/release/gate.py`, `core/cli/src/releases/checks.rs`, alike;
  docs/design/repository-ci.md); `release.yml` starts on every merge to
  main, the queue's run being over by then. A queue run tests only what
  differs from the main it was built on, so the gate proves a chain: from
  the released commit back along main's first parents, every commit is a
  merge the queue made (bound to its queue commit: the merge's tree and both
  parents, `Queue-Base`, `Queue-Head` as full commit ids, `Queue-PR`), whose
  floor runs are GitHub Actions' own dispatches on `queue/<Queue-PR>` titled
  exactly `<workflow> queue/base <Queue-Base>` and passed, until a commit
  with a full run: every floor workflow dispatched on main at exactly that
  commit with no base, all required checks passed, `MUST_RUN`'s jobs run
  (a skipped one counts only in a queue run of the chain, its `changes` job
  passed). The floor is `app`, `os`, `proofs`, `deps`, `storage` and `vm`:
  `vm-required` of every link's queue run and of the closing full run. A
  queue run's VM test "same as main" is a passed job, right in a chain; a
  full run has no base, so every VM test runs, and at least one `vm (…)`
  job must have run, all passed. A queue run whose `changes` says no VM test
  reads the change is right only in a chain. `vm-windows` stays advisory:
  `ADVISORY` in `gate.py` (the queue reads it from there) and in `checks.rs`
  leaves its jobs out. At most 100 first parents are walked, so about every
  hundred merges a full run is needed anyway; the refusal says so. The
  chain does not yet end at the last released commit: that needs the gate
  to verify the release's signed record, not built.
- An admin merge (or any commit the queue did not make) breaks the chain,
  and then only a full run of the released commit itself closes it, started
  by hand at release time with main at that commit; the refusal prints it:

  ```
  for w in app os proofs deps storage vm; do gh workflow run $w.yml --ref main; done
  ```

  Tonight's admin merges (#497, #499, #500, #502, #504, and #440 with #466,
  2026-12-22) are such breaks: the first release after them needs that full
  run.
- Proven trees are per job: each passing job of a queue run runs a step
  `proven <job>` in `app-required` (`linux`, `walk`, `platforms`, `android`;
  `.github/proven.py` reads it from GitHub). Main's runs test nothing and
  prove nothing. A queue run that ran Linux alone proves Linux alone.
- `app-required` is the run's result. A job counts when it passed, or when
  it was skipped and the changes job's plan (`run_<job>=false`) said it was
  not needed. A needed job that was skipped, or a failed or cancelled one,
  fails it.
- A queue branch built again cancels its older run (`concurrency`, `cancel-in-progress` for those only); runs
  for main, tags and other dispatches have one group per commit and are
  never cancelled.

- A push to a pull request starts no test, draft or ready (David,
  2026-12-22: a merge queue means one pull request gets runs, everything
  else waits). app, os, proofs, deps, storage and vm have no `pull_request`
  trigger: they run for the merge queue's dispatches, pushes to main,
  schedules and dispatches by hand. Main requires only `queue-tested`, and
  `.github/queue.py` reads no pull request's own runs, so nothing needed
  them. `.github/tests/test_workflows.py` fails if any workflow but
  `queue-label.yml` listens to pull requests. Before this, drafts ran their
  gates to fail on purpose and storage.yml ran its whole suite on every
  draft push; ready pull requests ran everything on every push, beside the
  queue's run of the same change.
- Agents open pull requests as drafts and push freely while
  the security review runs on each push, fixing what it finds. A pull
  request stays a draft until its agent is ready to merge it: feature
  complete, tests passing locally, security review clean. Then it is
  queued, and the queue's run is its CI. The security review runs in the coordinating session on every
  commit and push and speaks only when it finds something; its findings are
  relayed to the pull request's agent. A push with no findings about ten
  minutes after it counts as reviewed clean.

What a pull request needs (`.github/changes.py`, tests in
`.github/tests/test_changes.py`, run by every app run's changes job):

```
no app job    docs (*.md), Workers other than mail, box-only files (os/,
              *.nix outside app/): app, platforms, android and packaging
              all skip
Linux only    app/web, app/isolation, app/site (pages, styles, scripts,
              the same bytes everywhere; only Linux drives a window),
              app/check-native-ui.sh, app/tauri/src/walk_layout.js,
              the walk's Rust (app/tauri/src/walk*.rs) unless a file of it
              has code for Linux, Windows or macOS alone,
              fleet/fleet.json (compiled in as it is), workers/mail (the
              e2e test runs it under node), app/clean-linux-video.sh,
              app/package.nix, app/git-site.nix, app/android*
every system  .github/changes.py and its tests, .github/workflows/app.yml,
              Cargo.toml and Cargo.lock, all of app/tauri but the walk,
              any crate's Cargo.toml or build.rs, any other non-Rust file
              in a crate the app builds (a fixture may be read with other
              line endings), any path not listed here
Rust in the   every system when, before or after the change:
app's other     - the crate has code for one desktop system anywhere
crates            (cfg windows/unix/target_os linux|macos|windows/...;
                  cfg android or desktop is the same on all three)
                - the file uses the file system, paths, processes, the
                  environment, sockets, clocks, line endings, unsafe or
                  foreign code (std::fs, Path, Command, env::, tempfile,
                  Instant, "\r", ...)
                - a changed line declares something other crates use
                  (pub, impl, #[derive], macro_rules!): one system's code
                  elsewhere may call it
              otherwise Linux only
android       the Android crates' closure (the window's crate too), all of app/, Cargo files, app.yml
packaging     tauri.conf.json, app/tauri/Cargo.toml,
              app/clean-linux-video.sh, app.yml
```

The rules lean to running: a path they do not know needs every system. What
they can still miss (a pure crate's body change that only one system's tests
show) is the queue's blind spot: main tests nothing again.

### A change to one part

A bug fix confined to one part is tested by what tests that part, not by
everything that links it, so it merges in about the time of that part's own
tests. A change is one part's when every changed file, notes apart, is a
`.rs` file under `src/` or `tests/` of that part's crates, contract tests
excepted (`.github/changes.py`, `PARTS`). Anything else in the change (a
manifest, an `api.txt`, a build script, a Nix file, the lock, `.github`, a
shared crate, a path nobody listed) and it is tested as before.

`storage` is the one part so far. Its queue run has:

- `storage.yml`: the storage, network and transport crates' tests, Git over
  the storage and the scale tests, in both builds.
- `app.yml`: clippy of the changed crate and the tests of the app's device,
  which uses the storage; Windows and the Apple silicon Mac build the app
  (and test the app crates the change touches, of which storage has none);
  Android only when a changed file has code for it.
- `os.yml`: the storage's check against the released one in place of every
  crate's checks.
- `vm.yml`: the storage VM tests and one whole box (`whole`).

Its `part-only` job records that the run left things out. The release gate
takes no such run as proof: the released commit, or one between it and that
merge, needs a complete run (below), or nothing is released. The Intel Mac,
every other VM test and every other crate's tests run there.

### apt

A runner's apt once spent 15 minutes on 191 MB: a slow mirror, one file
stalled seven minutes. Every install goes through `.github/apt-install.sh`: a
silent connection is dropped after 15 s, an attempt after 2 min, and the next
takes Ubuntu's main archive first, keeping what was already fetched.

The app's Linux jobs keep the `.deb` files (`.github/actions/apt`), saved by
main's `linux` job once a week and image, about 0.2 GB of the 10. apt itself
takes a file it finds in its folder on its size alone, so the script hands it
only those whose SHA-256 is the signed index's. A release keeps nothing.

### Caches from main

Decided by David 2026-12-20: "cache the build of each OS and thing that is
currently on main, and update when PRs merge to main so that they always
build against most recent", and "an hour for an app build is insane".

- One cargo cache a job and system (`.github/actions/cargo-cache`):
- One cargo cache a job and system (`.github/actions/cargo-cache`):
  `linux-test` (Linux's tests and the walk), `platforms` (Windows and each
  Mac), `android`. It holds the registry and the whole target folder, so the
  third-party crates come prebuilt and so do this repository's own. Its key
  ends in a hash of the Rust sources (every `.rs`, `Cargo.toml`, `build.rs`,
  `Cargo.lock`, the toolchain file, `app/web` and `app/isolation`), not the
  commit: main looks its key up first (`lookup-only`) and builds and saves
  only when it is not there (`CARGO_CACHE_FRESH`), so a merge that changed no
  Rust builds nothing. Main's build is the tests compiled, none run, and it
  saves as soon as that is done: a queue run's `linux` does the same before
  its tests. The queue's runs restore main's newest and never save. A tag
  restores none: what a release ships (and anything signed for boxes or
  people) is built from its own commit alone, never from a cache, whose
  contents nothing checks.
- The packages have no cargo cache (2026-12-22). No test read them, a tag
  restores none, and four of about 1.1 GB each pushed Windows' and the Intel
  Mac's out of the 10 GB. Main therefore bundles nothing on a merge; the
  daily schedule bundles every system.
- The other caches main builds, each only when its key is new: storage's
  dependency cache (Swatinem's `storage-feedback`, looked up by
  `cache-lookup`, built by `cache` with the tests compiled and none run),
  proofs' elan, `lake build` of the models and of the code, and the Aeneas
  package (keys on their Lean sources), and Tauri's command (keyed on its
  version). Per Rust-changing merge: about 7 to 10 minutes on Linux and 20 on
  Windows (measured with the earlier dependency profile); the Macs' caches
  daily (01:30 UTC); storage only after a `Cargo.lock` or toolchain change;
  Lean only when its sources change. A merge of docs or CI alone builds
  nothing.
- The replaced entry is deleted as soon as the job that saved its successor
  ends (`caches-linux`, `caches-android`), and the rest at the end of the run
  (`caches`), so both are held only for minutes. These jobs, on main only,
  are the only ones allowed to delete caches, and build nothing.
- The room (`cache.py`, `BUDGET`): GitHub keeps 10 GB and drops the least
  recently used beyond it. Each entry has a line, the lines stay under 9 GB
  (`.github/tests/test_cache.py`), and `tidy` warns when an entry outgrows
  its line. Every job says whether it got a cache (a warning when it got
  none), how old it was and how many crates it compiled.
- Cargo decides what to rebuild of our own crates by file times, and a
  checkout makes every file new: that rebuilt all of them on every run, so
  the old caches held the dependencies alone. The restore now sets each
  tracked file's time from the commit the cache was built at (written beside
  it): unchanged since then, older than its build; changed, now. Cargo then
  rebuilds only the crates a change touches and the crates above them.
  Third-party crates are not keyed by time, so they always come from the
  cache.
- Left out of a saved cache: incremental state and packaged bundles. Test
  and program executables stay: they are 4.3 GB of a 10 GB target and 0.48 GB
  stored, and linking them again took 213 s on four cores against about
  14 s to restore them. The save is compressed with zstd 10 (9% smaller than
  the default 3 for 24 s once a merge; restoring takes the same).
- Not sccache or a Nix binary cache on GitHub's cache: both write one cache
  entry a compiled crate or store path, thousands of them, which the 10 GB
  cannot hold and which pushed main's own caches out. `check.yml` (ghbuild's
  lane) used magic-nix-cache that way: 4,347 of the 4,351 caches on
  2026-12-20. It no longer does; caching our own Nix outputs waits for
  David's choice of where.
- Packages: what ships to other people, a public release (`app-v*` tags),
  is built with `profile.app` (whole-program optimisation, one codegen unit,
  never cached). Everything else, the packages the queue and the daily
  schedule bundle and `nix build .#commonty-app` on our own computers,
  uses `profile.quick` (release optimisation, 16 codegen units, no
  whole-program optimisation). Nothing of theirs is signed for boxes or
  published to people. Tauri's command is built once a version and system and kept
  (`TAURI_CLI`, `tauri-cli-<os>-<arch>-<version>`).
- A run that restores no cache (the first after a toolchain or
  `Cargo.lock` change falls back to the newest of its job, then to nothing)
  builds everything, and main's next save is warm again.

### One build a job

A job chooses its packages once. `.github/app-build.sh` builds the window,
the bundled commands and the test agent with every app crate selected, in the
tests' profile, and the walk, Linux's tests, Windows and the Macs all start
with it: cargo then works out one set of features and the tests reuse what the
commands built. Before, four selections built four sets: 1,801 compilations
on Windows against 1,298 now (cargo's unit graph, 2026-12-22).

Windows' clippy is a job of its own beside its tests (`platforms-lint`), which
reads their cache and saves none. The Apple-silicon Mac lints the Macs' code
for both; no app crate has code for one Mac's processor
(`.github/tests/test_units.py`). Linux lints in its own job.

A `cargo test` of other packages is another set of features, and with it
another build of every crate above the first that differs. So the device's
recovery tests, run by themselves against a software TPM, name the same
packages and filter (`--lib e2e_recovery`).

A feature turned on in a crate low down (`zeroize`, `serde_json`, `chacha20`)
would rebuild everything built on it. So the app's tested jobs take every
outside crate's features from the whole workspace, whatever they select
(`.github/actions/cargo-unify`: Cargo's `feature-unification = workspace`).
Cargo has this on nightly only: a pinned nightly cargo drives the job's
stable rustc, which is also what build scripts and crates that probe for
nightly see. What ships is built by stable cargo alone, with each package's
own features.

Measured on four cores (2026-12-23), batch 5 built over `main`'s build: 6 min
20 s and 248 outside crates, against 10 min 10 s and 395. A build of `main`
from nothing compiles 786 crates against 783. Much of the 248 is new: host
copies (build scripts, procedural macros) with features of their own.

`cargo test` runs one test binary after another, and most of a binary's time
is waiting. Linux's unit tests go through `.github/test-run.py`: cargo builds
and hands each binary over, and four run at a time, the longest first. On four
cores, 350 binaries took 19 min one after another and 6 to 7 min this way.
A test must therefore keep to folders and ports of its own.

### Debug information and optimisation

`Cargo.toml`'s dev profile, which tests inherit, so CI's test builds, `cargo
build` and `cargo test` on our own computers get the same (release, app,
quick and worker profiles are unchanged):

- Our crates keep line tables only: a panic and a backtrace name the file and
  line; a debugger shows no variables. Dependencies and build scripts carry no
  debug information.
- Dependencies are built at opt-level 1, not 3, except ciphers, hashes, key
  derivation, signatures, compression, pictures and video, listed there one
  by one. Measured on four cores (2026-12-22), building the app's crates and
  their tests: 856 s against 1,004 s, 9.5 GB of `target` against 10.0, and the
  app's tests took the same time.

## Merge queue of this repository

Decided 2026-12-17 (David). GitHub's own merge queue is for organisations;
this repository belongs to a user, so the queue is ours: `.github/queue.py`,
run by `.github/workflows/queue.yml`, tested by `tests/ci/queue.sh`
(`checks.x86_64-linux.merge-queue`).

Why: with "branches must be up to date", every merge to main sent every
other pull request back through an hour of checks, one at a time. The queue
tests the pull requests waiting together, against main as it will be, and
merges them in order.

To merge a pull request, queue it, never merge it yourself:

```
gh pr edit <n> --add-label queue
python3 .github/queue.py status        # the queue, from a checkout
```

It is merged when its turn passes, or labelled `queue-failed` with a
comment linking what failed. Fix it and add `queue` again; `queue-failed`
goes by itself.

How it works:

- Order is when `queue` was added (last added, last served).
- A pull request has no runs of its own (no workflow but the label's
  listens to pull requests): the queue's run of it is its only CI, and
  Windows, the Macs and the bundles run there when the change needs them.
- One driver at a time (concurrency group `queue`), started by the label
  (`queue-label.yml`), by hand, and every 15 minutes, which also takes up a
  push to or the closing of a queued pull request while none runs and
  replaces one that died. The label's workflow runs on `pull_request`, with
  no secret and only `actions: write`, and does nothing but dispatch main's
  `queue.yml`: GitHub refuses `pull_request_target` on public repositories
  by default, and at worst a branch's copy starts a driver early. It polls every 90 seconds until the queue is empty and
  hands over to a new run before GitHub's six hours. GitHub keeps one run
  waiting in the group and cancels the one waiting before it, so the label
  and the hand-over dispatch nothing while a driver already waits: the
  cancelled `queue` runs in the list (2026-12-22: 12:22, 12:34, 12:44,
  14:53) were such waiting drivers, never a driver that had started, and no
  test was lost with them.
- A label appends a combination behind the ones being tested: their
  branches, runs and results stay as they are (`tests/ci/queue.sh`, 14).
  What builds combinations again is only what changes their trees: a
  failure, a conflict, a pull request taken out for a push, or main moved
  by anything but the queue.
- Nothing is dispatched twice: before dispatching a workflow on a queue
  branch or main, the driver looks for a run of it on that commit by the
  queue's identity with that base that has not finished, and dispatches
  nothing while there is one. On a queue branch a second dispatch would
  cancel the first (the gated workflows' concurrency). Such a run is never
  adopted, since only a run a dispatch answer names is the queue's: when a
  driver has lost the record of its runs, it waits for them to end and
  then asks again (`tests/ci/queue.sh`, 15).
- One pull request gets runs at a time (`QUEUE_DEPTH`, 1; David,
  2026-12-22): the front one A is built as a merge on a throwaway branch,
  `queue/A`, main+A, and the next only once A merged or was taken out
  (`tests/ci/queue.sh`, 16). With a greater depth the next ones are built
  behind it: `queue/B` is main+A+B, and so on.
  Each commit says what it holds (`Queue-PR`, `Queue-Head`, `Queue-At`), so
  the driver keeps no state: the labels, the branches and their runs are
  all of it.
- The six gated workflows (`app.yml`, `os.yml`, `proofs.yml`, `deps.yml`,
  `storage.yml`, `vm.yml`) are dispatched on each branch at once, with `base` the main they are built
  on. `changes.py` picks the jobs from the difference between main's tree and
  the branch's (`CHANGES_TREE`), so each combination runs what all its pull
  requests together need. A newer build of a branch cancels the runs of the
  older one.
- A combination passes when, for each workflow, the latest run the queue
  dispatched on that exact commit succeeded and that run's own gate check
  (`app-required`, `os-required`, `proofs-required`, `cargo-deny`,
  `storage-required`, `vm-required`, from GitHub Actions, in the run's check
  suite) is green. Main's protection names `queue-tested` alone, so the
  storage and VM tests gate main through the queue (David, 2026-12-22); like
  the others they pass at once when `changes.py` finds nothing of theirs in
  the combination (for the VM tests: only notes, proofs or other workflows'
  files), and the Windows guest tests do not hold it (vm.yml's
  `vm-windows`, docs/design/repository-ci.md, VM tests). A run is the queue's
  only by its id as GitHub's dispatch answer names it
  (`return_run_details`); a dispatch answered without one stops the driver
  rather than guess which run on the branch is its own. The ids are kept by
  the driver, and written in a `queue-runs` check on the commit for the next
  driver, but that record is only a hint: every run it names is read back
  from GitHub and counts only if it is that workflow, on that branch and
  commit, a `workflow_dispatch` by GitHub Actions' own token, with the
  commit's `Queue-Base` in its run name (each gated workflow's `run-name`
  carries its `base` input), from this repository. A run anyone else
  dispatches on the branch, with another base or by hand, counts for
  nothing. A cancelled run with no failed job is asked for again: a cancel is not a result.
- When the combinations up to some pull request have all passed, those pull
  requests merge, in order, each with a merge commit, as soon as they pass;
  the ones still running carry on, since their base is the same tree.
- Before each merge, the merge of main as it is now with the tested head
  (the two commits GitHub's merge joins, the head pinned by `sha`) must be
  the tree the queue tested; if not, the branch is built again on main and
  tested again. After it, main's new commit must have exactly those parents
  and that tree; a merged tree that differs (which only a bug in GitHub or
  here could cause) stops the queue with a `queue/stop` branch until someone
  has looked and deleted it. GitHub's own test merge (`refs/pull/<n>/merge`)
  is not used: it is not made again after a merge by GitHub's own token, so
  in the trial it still stood on the old main minutes later.
- The first failing combination, once everything before it passed, takes
  its pull request out (`queue-failed`, a comment with the failed run) and
  the ones behind are built again without it. A failure behind a
  combination still running waits: the one in front may be the cause.
  Nothing is retried: a flaky test is a bug, fixed before anything else.
- A combination fails the moment one of its jobs that got a machine fails
  or times out, whether its run is over or not (2026-12-22: #350's Linux
  job failed and its other runs went on using ten machines). The driver
  reads the jobs of each run going, one call a run a pass: about 360 calls
  an hour, at most 600 while stopping runs, under GITHUB_TOKEN's 1,000. It
  cancels every run of the combination (a cancel reaches queued matrix jobs
  too; one still going five minutes on is force-cancelled), takes the pull
  request out with the job, its failed step and its link, the other jobs
  failed by then and the runs it stopped, and starts the next combination
  only once the stopped runs are over. A job GitHub gave no machine is no
  failure (its retry comes when the run is over), the gate job only
  reports, and a job the queue cancelled is no result. Main's own push runs
  always finish: the release needs them.
- A job GitHub never gave a machine is no result (#363, 2026-12-22: its
  `platforms (macos-latest)` job was cancelled after 15 minutes with no
  runner and no step run, "not acquired by Runner ... capacity
  constraints", and the queue took it out with every test that ran green).
  When the only failed jobs of a run's latest attempt are such jobs (no
  runner name, no step started, cancelled or failed) and the gate job that
  reports them, the queue asks GitHub to run that run's failed jobs again
  (`rerun-failed-jobs`): the same run, the other workflows' runs and
  results kept. Each try is logged and comes at once, on the next pass:
  GitHub already waits 15 minutes before it gives up on a job, and a gap
  only loses our place in line. After six attempts in all the pull request
  goes out with a comment that it was GitHub's capacity, not a failure. A job
  that got a machine and failed, was cancelled or timed out is a result and
  is never run again. The run still counts only as `genuine` says: an
  attempt someone else asked for has their name as its triggering actor
  and counts for nothing, and the gate check read is the newest one in the
  run's check suite, the latest attempt's. In #363's window main's run and
  the queue's asked for four Macs between them, under the account's five:
  both `macos-latest` jobs went without a machine while both
  `macos-15-intel` jobs started at once, so it was GitHub's arm capacity,
  not the two runs crowding each other (`tests/ci/queue.sh`, 17 to 20).
- Macs are the scarce machines (decided 2026-12-22, from the last ten days'
  1,332 Mac jobs: arm64 20% given no machine, Intel 8%; with five or more
  of our own Mac jobs waiting or running, arm64 24% and a median wait of 9
  minutes, with four or fewer 10 to 16% and under 2 minutes). So:
  - main asks for no Mac on a tree the queue proved: its Mac tests and
    bundles there would only refresh the caches. A merge the queue did not
    test runs them on main as before. The skip rests on `.github/proven.py`
    and is exactly as strong as it: its trust in a `proven-app-<tree>-<job>`
    artifact found by name is what #440 replaces with GitHub's own record of
    the run and its gate job's steps.
  - the caches and the Mac bundles are refreshed once a day instead, by
    app.yml's schedule (01:30 UTC, outside the 04:15 to 07:15 release
    window): every system's tests in cache mode and every bundle, after
    waiting until no queue run wants a Mac. It is then the only place Mac
    bundles are built between releases, so a failure opens (or comments on)
    an issue at once rather than waiting for release night.
- A Mac's cargo caches name its image (`cargo-macOS26-ARM64-...`): a build
  against one Xcode's SDK is never restored into another when a label moves
  to a newer image (`macos-latest` is `macos-26-arm64` since before 0.12,
  whose binaries were linked against SDK 26.5). The oldest macOS the app
  runs on is said, not left to the SDK: Tauri's `minimumSystemVersion` 10.13
  in Info.plist, `MACOSX_DEPLOYMENT_TARGET` 11.0 for the arm64 build
  (arm64's own floor), as the released 0.12 has; the bundle job checks the
  built app (`.github/macos/minimum.py`): Info.plist 10.13 and no binary
  asking for a newer macOS than 11.0 (arm64) or 10.13 (Intel).
- A queued pull request is finished: nothing is pushed to it while it waits
  or runs (David, 2026-12-22). A push takes it out (`queue-failed`, a
  comment naming the head it was labelled with and the one pushed), its
  queue branch goes and with it its runs, the ones behind are built again
  without it, and only a person queues it again. Neither head is tested or
  merged. A push between the label and the driver's first look is caught
  too: the head that counts is the branch's last push at or before the
  label, from the repository's activity (`GET /repos/{repo}/activity`,
  pushes and force pushes with their times). When GitHub lists no push of
  the branch that old (its activity is kept for a limited time) the head
  the driver first sees stands for it, and a push in that gap is not
  caught.
- Main moved by anything but the queue: every combination is built again on
  it.
- A tree already proven is not tested again (`.github/proven.py`), on
  GitHub's own record alone, never an artifact (any job can upload one of
  any name): the tree is one main had (first-parent history), a successful
  run of that workflow of that tree was main's own (head on the same history)
  or the queue's dispatch, and its gate job ran the step `proven <job>`. A
  pull request's own runs prove nothing: they test a merge GitHub made.
- The VM tests keep no proof: `vm.yml` never runs for main, and a queue run
  compares with main's head (VM tests of this repository). Storage is not
  proven this way.
- A queue run does not repeat what an earlier queue run already passed
  (`.github/passed.py`): a batch that fell out on one line runs again only
  what that line reaches. A job records what it tests in the name of a step,
  `key <k> of <legs>`, before it tests anything: a VM test's derivation
  (`actions/vm-kind`, a step before the test), or for `app.yml`'s,
  `storage.yml`'s and `os.yml`'s jobs a hash of the job's name, the run's
  base and every file of the tree (`app.yml` and `storage.yml` leave out the
  VM tests' scripts, `tests/**/*.py`, which their jobs never open). A later
  run leaves a job out when one earlier run passed it, every leg, on the
  same key. Only GitHub's record of runs, jobs and steps counts, never an
  artifact or a cache: a run of this repository's workflow of that name, on
  a `queue/` branch, dispatched by the queue's bot, whose `.github` is this
  commit's or main's, and a job that itself concluded `success` within three
  days. Every page of the three days' runs and every attempt is read, and
  where there are more than that nothing is taken. A key any such job failed
  on is never taken, nor a job listed in `FLAKY`. The reading job (`passed`)
  holds the token, checks nothing out and runs main's copy of the script;
  outside a queue run, or when GitHub cannot be read, everything runs. When
  that job itself dies, `changes` is skipped (`app.yml`, `storage.yml`,
  `os.yml`), and each gate job requires `changes` to have succeeded; on
  `vm.yml` `changes` runs, the tests are skipped and `vm-required` fails.
  `storage.yml`'s coverage and `os.yml`'s flake checks always run.

  **The release gates follow every reuse.** A job left out says so in a step
  `reused <run> <job>: <key>` (in `passed`, or in the VM test's own job).
  Both gates (`.github/release/gate.py`, `core/cli/src/releases/checks.rs`,
  on the same cases, `reused_cases.json`) read that run and refuse the
  commit unless it is the queue's run of that workflow, its `.github` was
  this run's or the base's, and every leg of the job recorded that key and
  passed there, with no failure on it. A job that was itself left out
  records no key, so nothing chains. `proven.py` marks no reused job proven:
  a skipped job's `proven` step does not run.

  What it trusts that it did not before: a pass of up to three days ago,
  so a new runner image, tool or anything a test fetches from the network
  is not tried again on an unchanged tree; and a test that passes only
  sometimes stays passed until it has failed once on that key. A change to
  `.github` can write any step name it likes, but it can also report
  success outright: what guards that is review of `.github`, as before.
  Such names are read only by a run whose own `.github`, or main's, is that
  very one.
- After merging, main's cache builds: merges by GitHub's own token start no
  push runs, so the driver dispatches `app.yml`, `storage.yml` and
  `proofs.yml` (`CACHES` in queue.py) on main once; they test nothing.

### How a merge is allowed

Main requires one check, `queue-tested`, from GitHub Actions (app 15368),
and no longer requires branches to be up to date. The driver sets it on a
pull request's head only after the comparison above, just before merging,
and turns it red if the merge then fails, or if it finds one left green by a
driver that stopped in between. So a pull request can merge only as the
queue merges it, onto the main it tested against.

It is set as a commit status, by GitHub Actions' own token, with a check run
of the same name beside it for the pull request's page. The status is what
protection reads: a check run the API makes is filed under the commit's
oldest GitHub Actions check suite, and when that suite is a workflow's run
since superseded on the same commit (a draft's run, before "ready for
review" started another) protection does not see it and answers that
`queue-tested` "is expected" (#392, 2026-12-22, fifteen tries). A status
belongs to no suite. The source pinned to GitHub Actions still holds: a
status someone sets with a personal token is from no app, and counts for
nothing. If GitHub still answers "is expected", the queue does not try
again every pass: it takes the pull request out, its status red, with the
tested commit and tree and the main it was tested on, for a person to
merge by hand while main has not moved.

It is as strict as before: then, main required its checks on the pull
request's merge with an up-to-date main, which is the tree that landed.
Now each merge on main is the tree a combination passed, checked before and
after merging. Weighed and not taken:

- Pushing the tested commit to main (a fast-forward, the tested commit
  itself): main requires a pull request, and a user's repository cannot let
  a workflow's token bypass that.
- Keeping the gate checks required on the pull request's head: they would
  be of the pull request's own run, against a main since moved, and would
  hold merges back on runs the queue already repeated.
- A check run alone (as first built): GitHub files it in a suite it picks,
  and protection does not see one in a superseded run's suite (above).

### Tokens and threat model

The repository's default workflow token is read-only (Settings, Actions:
`default_workflow_permissions: read`). What each workflow on main asks for:

```
app.yml      contents: read; its changes job also actions: read (proofs)
             and pull-requests: read (the queue label)
os.yml       contents: read
proofs.yml   contents: read
deps.yml     contents: read
check.yml    contents: read
queue.yml    nothing at the top; its one job: contents, pull-requests,
             issues, actions, checks and statuses write. Optional
             QUEUE_TOKEN secret
queue-label.yml  nothing at the top; its one job: actions write, no secret
```

- The driver runs main's own `queue.yml` and `queue.py`
  (schedule, dispatch), never a pull request's: it checks out main and only
  reads pull requests' commits with git (`merge-tree`, `commit-tree`);
  nothing from a pull request runs with its token or QUEUE_TOKEN. The
  label's workflow can only dispatch it, on main.
- It queues only pull requests from this repository's own branches, opened
  by the owner, aimed at main and not drafts. Anyone else's is labelled
  `queue-failed` and never built: a fork's code never reaches a queue branch
  or a token, and a fork's runs get no write token and no secret.
- The gated workflows' runs on a queue branch are those of the combination's
  own workflow files with their own permissions (`contents: read`); no
  secret reaches them.
- GitHub's own token may not push or merge a change to `.github/workflows`.
  A `QUEUE_TOKEN` secret (a fine-grained token for this repository only:
  contents, pull requests and workflows, read and write) lets the queue take
  those too; it is used only to push queue branches and to merge, and its
  merges start main's push runs themselves. A token GitHub refuses (401 on the
  repository) is dropped for that run with a warning to renew it, and the
  queue drives as it does without one. Without it the queue takes such
  a pull request out, saying so, and the owner merges it past protection
  the old way: up to date with main, every gate green on it.
- The release train (`.github/release/gate.py`) counts only push runs on
  main: a dispatch's inputs are chosen by whoever dispatches it. Merges by
  GitHub's own token start no push runs, so without `QUEUE_TOKEN` a commit
  the queue merged is never released; the next merge with push runs (by
  `QUEUE_TOKEN` or the owner) releases everything before it.

What the queue checks, so that nothing but its own runs passes a tree:

- Its runs: named by GitHub's dispatch answer, then each read back from
  GitHub (workflow, branch, commit, event, dispatcher, base in its run name,
  repository) before it counts, and the gate check bound to that run's
  suite. Forged `queue-runs` records, runs dispatched by hand or by another
  workflow with another base, and runs found on the branch are ignored.
- A failed gate run of a combination decides, named in `queue-runs` or not,
  and so does a failed job of an earlier attempt. Otherwise another pull
  request's workflow (same repository, write permissions) could start the
  gates again on the combination in front, rewrite the record and have a
  later pass hide the failure.
- Proofs (`.github/proven.py`): as above; a run of a commit main never was,
  by a tag named `main` or in a merged branch, proves nothing.
- The merge: main with the head, and then main itself, must be the tested
  tree; otherwise nothing merges, or the queue stops at `queue/stop`.

What a same-repository branch can still do, and why that is no weaker than
before the queue:

- A branch's own `pull_request` runs use the branch's own workflow files,
  and GitHub lets those ask for write permissions on a branch of this
  repository (not a fork's), the default notwithstanding. Such a workflow
  could post a green `queue-tested` (or any check) from GitHub Actions on
  its own head, or dispatch a run with the right base. Before the queue the
  same branch could make its gates pass by editing them. Either way it is a
  change to `.github/workflows` in the pull request's own diff, in plain
  sight, by the owner's own agents; the gates guard against mistakes, not
  against the owner.
- A dispatched run with the right base on the right commit is a genuine run
  of that combination's own workflows: if it counted, it would test the
  same tree the same way. It does not count anyway: the dispatcher must be
  the queue's.
- Closing the first gap needs `queue-tested` from an identity no workflow
  on a branch can hold: a GitHub App of our own whose key is kept in an
  environment open to main only, with main's protection pinning that app.
  Not built: a new GitHub App is David's decision.
- The owner, an administrator, can merge past protection; that is outside
  what the queue guards, and such a merge is never released by itself.
- The release gates read the queue's runs back to a full run (main runs no
  CI). What can still make a release of an untested tree: somebody with
  write access, plus an admin merge of that very tree. Write access lets a
  workflow of their own (`pull_request`, `actions: write`) dispatch a
  passing run on a branch named `queue/<n>`, which GitHub records as GitHub
  Actions' own dispatch; the gates bind it to the queue's commit of that
  tree, both the merge's parents and its message, so it counts only for a
  merge the queue made of exactly that tree, or one an administrator made
  that looks so. Taking `actions: write` from `queue-label.yml` would not
  close it: a branch can add a workflow of its own.
- What would close this class: the queue's dispatches made by a GitHub App
  identity of our own (its key in an environment open to main only), and
  the gates asking that `triggering_actor` be that app, not
  `github-actions[bot]`, which any workflow of the repository can act as.
  The same app would post `queue-tested`. David creates it; not now.

## VM tests of this repository

Decided 2026-12-14, replacing the laptop gate of 2026-12-07: GitHub is the
gate for the VM tests (`vm-test-run-*` checks: a test box, and in the CI
tests a job VM inside it). Since #311 (2026-12-17) they run on GitHub's own
runners, one job a test, and pass or fail like any check
([repository-ci.md](repository-ci.md), VM tests, which also has what makes
a job VM inside the test box slow on GitHub's AMD runners). Nothing is
advisory or inconclusive.

Each VM test has a job of its own from the start of the run; nothing is
planned first (David, 2026-12-22: it should take seconds). Its names are read
from `tests/default.nix` without nix (`.github/vm-order.py`; `os.yml`'s
`checks` holds them to nix's own), longest first by the time each took in
vm.yml's last five runs (GitHub's job records), else `.github/vm-times.json`'s
minutes, updated by hand now and then. Sixteen run at once. In a queue run each job evaluates its
test at main's head and at the change, side by side, and ends green without a
build when the derivation is the same; otherwise it runs it. Nothing is stored
or signed. A change to `.github`, a test the change adds, and an evaluation of
main's head that fails all run. `vm-required` asks for a passed job for every
test. Box containers are left out the same way: the runner's kernel, KVM and
ZFS are GitHub's. `vm.yml` runs on no push and on no schedule (David,
2026-12-22); what a derivation does not show (the runner, the time, the
network) is checked when a test next runs. An admin merge goes round the
queue, so what it changed is not tested by the next queue run either: an
allowed blind spot (David, 2026-12-22).

## Units and their promises

Decided by David 2026-12-20: "Things get split properly and only evaluated
when promises change and we test them to make sure they are upheld. We then
cache the build of each OS and thing that is currently on main, and update
when PRs merge to main so that they always build against most recent."

- A unit is a crate of the workspace. The app is split the same way: the
  window's crate (`app/tauri`, `commonty-app`) only wires together the
  device (`app/device`, `commonty-app-device`: the key store, signing in,
  the storage client, the lock, settings, boxes, the feed) and one crate a
  service (`app/photos`, `app/movies`, `app/mail`, `app/git`,
  `app/computers`, `app/games`, `app/org`, `app/updater`). A service adds
  to the device through an extension trait (`PhotosExt`, ...); the device
  names no service and calls them through `commonty_app_device::hooks`,
  which the window registers before it starts (`services.rs`).
- A unit's promises are its public API and its contract tests:
  - `api.txt` beside its `Cargo.toml`: every public item, one a line,
    sorted, written from the source by `.github/api.py` (no build, no
    library). Bodies, private items and comments are not part of it. The
    changes job runs `api.py --check`: a change to a unit's public API that
    does not update its `api.txt` fails, so the file is always the code's.
  - `tests/contract.rs`: the unit's promises as tests through its public
    API, one promise a test, named as the promise.
  - its `Cargo.toml` and `build.rs`, which decide what dependents get.
- What a pull request runs (`.github/units.py`, tests in
  `.github/tests/test_units.py`):
  - the tests of every unit it touches (a file inside the crate's folder,
    or a file the crate reads from outside it: `fleet/fleet.json`,
    `workers/mail`, `app/tauri/tauri.conf.json`);
  - when it changes a unit's promises, the tests of every unit that depends
    on it, all the way up the cargo graph (dev-dependencies included);
    otherwise those dependents are skipped;
  - the walk's sections of what it touches (below);
  - everything, when it changes the workspace's `Cargo.toml` or
    `Cargo.lock`, or CI's own rules.
- The merge queue's run of a change is its test, and the release gate
  proves the chain of such runs back to a full run (above). A pull request that ran less
  than everything proves nothing for the merge: only a full run's
  `proven <job>` step runs (`.github/proven.py`).
- An internal change that breaks a dependent anyway is a promise that was
  never written down: main catches it, and the fix is a contract test.

```
change                                      runs
a unit's src, not its api.txt               that unit's tests (+ its walk sections)
a unit's api.txt, tests/contract*.rs,       that unit and every unit above it
  Cargo.toml or build.rs
app/web/screens/<service>/                  the walk's <service> section
other app/web, app/isolation, walk.rs,      the whole walk
  app/tauri outside the walk's fixtures
app/tauri/src/walk_<service>.rs             the walk's <service> section
Cargo.toml, Cargo.lock, .github/            everything
docs, *.md                                  nothing
```

### The walk in sections

The walk (`app/tauri/src/walk.rs`, `--walk`) is split into sections: a
short shell (signing up, Home, the offline banner, locking and unlocking,
the empty states) and one section a service: `mail`, `photos`, `movies`,
`files`, `git`, `settings`, `games`, `computers`, `org`. A step belongs to
the section of the last boundary at or before it (`DESKTOP_SECTIONS`,
`PHONE_SECTIONS`); `WALK_SECTIONS=photos,git` walks the shell and those
sections in the walk's order (with any section they need, `NEEDS`), unset
the whole walk. Each section starts from Home or from a screen it opens
itself, so it holds alone; `NEEDS` names the one that relies on another's
steps: `org` walks with `settings`, whose screens and Home order its steps start from. The sections a pull request walks come from its units (`WALKED` in
`units.py`: the device is `settings` and `files`, app-core every section)
and its pages (`SCREENS`).

#### The walk side by side

A step waits 1.4 s before it is first looked at, and each screen is then laid
out at six sizes, so the whole walk takes about 17 minutes however fast the
machine. `.github/walk-shards.py` splits the sections asked for over up to
three machines of about equal time (`org` with `settings`); each walks the
shell and its share, one of them also the agent test. No step, wait or budget
differs.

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
  may go anywhere (`runs: any-box`) is a public one. A job with a secret,
  an OIDC token or an environment, or no runner image, is not sent to any
  box.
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

- OIDC tokens and environments (and their secrets) on queued jobs; stopping a job
  sent by hand.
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

# Remote computers and hosting

Status: designed 2026-12-08 (David, in conversation); remote computers
being built (Built and not yet). Open questions are listed near the end.

This page covers members running their own code on the fleet: remote
computers (a persistent Linux machine of their own, reached over SSH) and
sites (hosting like Vercel: a repository built into a server and static
files, with previews and custom domains), and the databases beside them. It
sits on the control plane (control-plane.md) for placement, CI/CD (ci.md) for
builds and deploys, storage (storage.md) for disks, files and logs, and
accounts (accounts.md) for grants, organisations and moderation.

## Goals

- Anything a member would put on a small VPS or on Vercel, they can run
  here.
- Unlimited on your own hardware; a fixed, fair allowance on other people's.
- The member chooses where each computer, site and database runs.
- Nobody can use Commonty to run malicious code on someone else's box: the
  box owner's home is protected, and mining and abuse are stopped.
- $0 spend: nothing here needs a paid Cloudflare plan.
- Each limit is a number in the fleet settings, not in code.

## Remote computers

- A remote computer is a persistent Linux machine of the member's own, with
  saved settings: cores, memory, disk, access rules. Never called an
  "instance".
- The member picks an OS image (Ubuntu, Debian, Fedora, NixOS) and installs
  software with its normal package manager. A devcontainer.json is optional.
- Images come from the one library shared with CI (images.md, proposed
  2026-12-15): bases NixOS, Ubuntu, Windows; Reset system, keep my files;
  how a running computer hears of a newer version.
- Reaching it (decided 2026-12-08):
  - SSH through the app, in Developer settings. The key stays in the app.
    The computer is on its owner's private network (Networking), and SSH
    goes to `<computer>.<owner>.internal` over it (decided by David
    2026-12-10: no vsock and no vsock daemon; the box opens no port, and
    the guest's QEMU network takes nothing in).
  - A terminal in the app.
  - VS Code over the same SSH.
  - An optional public web port per computer, on the sites addressing
    (Addresses and domains). Off by default.
  - Port forwarding through the app: `commonty computer forward`, and VS
    Code's own forwarding.
- Its disk lives in storage: changed parts are saved continuously as
  encrypted chunks, and restoring uses storage's version history (storage.md,
  History). There is no separate snapshot system.
  - The box tracks changed blocks (QEMU's dirty bitmaps) and streams them
    every few seconds, so at most a few seconds are lost, and what is kept
    is crash-consistent, like a power cut (decided 2026-12-09).
  - The app gives the box a key per computer, sealed to that box and scoped
    only to writing that computer's save folder in the owner's space; it
    reads nothing else. The box writes encrypted changed-block chunks and a
    manifest per save, and the app records them as versions in storage's
    history. Games' per-VM world saves use the same scoped key.
- Always on, for a computer (decided 2026-12-09, like AWS and GCP
  auto-recovery): no standby VM. If its box dies, the controller restarts
  it on another eligible box from the disk in storage within a minute or
  two, and tells the owner. It is one VM, never two copies.
- Save now: a quiesced, consistent save. Also made periodically.
- Clone: a copy-on-write copy of the disk.
- Stop and start. A stopped computer uses storage only. Optional idle
  auto-stop in metered mode (Allowance).
- Resize. A disk only grows.
- Rebuild, keeping /home, or wipe everything.
- A rescue console.
- Delete moves it to Trash.
- Docker works inside it. Nested virtualisation only on boxes that support
  it, as a placement requirement.
- Templates: from a devcontainer.json or from a saved computer.
- An optional dotfiles folder in Files, applied to each new computer.
- Boxes report the largest computer they can hold. A computer moves only
  when its box fails or leaves.
- No GPU or vGPU access yet.
- Windows computers (decided by David 2026-12-15): only on the owner's own
  box with a Windows licence in its firmware, holding that box's one
  Windows slot while running; Windows CI then waits or uses another
  licensed box (images.md, Windows computers).

## Sites (hosting)

- One foundation (David's choice, 2026-12-08): a site is built from its
  repository into a server plus static files.
- The framework is detected from the repository, as Railpack and buildpacks
  do. A Dockerfile is optional and wins when present.
- Static files are served from storage.
- The server sleeps when idle and wakes on a request. Always-on sites never
  sleep.
- Every pull request gets a preview address (Environments and previews).
- Sites can have persistent disks.
- Hosted code gets the open internet, with the limits in Isolation and
  abuse.

## Databases

- One-click add-ons: Postgres, MySQL and Valkey.
- Each runs in its own VM on an encrypted disk.
- Frequent encrypted backups to storage, with point-in-time restore.
- A primary and a standby for always-on.
- The same placement choice as sites and computers. The UI recommends My
  hardware only for databases.
- Placement keeps a site and its database in one home, the standby in
  another.
- No separate database limits: a database draws from the member's one
  allowance. In metered mode it can sleep with its site. The standby is not
  charged to the member.
- A connection pooler in front of each, for scaling (Scaling).
- No queue service of our own: Valkey or Postgres with normal libraries
  (Background work).

## Where things run

- Each computer, site and database has a placement choice, the member's own
  (decided 2026-12-08). It is shown as a positive option, not a warning:
  - Any box: the default.
  - My hardware only, "for your most secure projects".
- Unlike CI and storage, nothing forces own hardware here; the member
  decides. Secrets have their own rules (Secrets).
- For an organisation, My hardware only means the organisation's boxes.
- Always-on sites and databases use the control plane's placement: at
  least two copies on different homes, replaced on loss (control-plane.md,
  Agreed behavior). No separate failover. The member's device places them
  from the boxes' free capacity and its own homes, signs the choice, and
  the copies take over from each other box to box; Cloudflare never learns
  where copies are ([addresses.md](addresses.md), Copies across homes).
- An always-on computer is one VM: when its box is lost, the controller
  places it again on another eligible box (the same placement choice, My
  hardware only included), which starts it from the disk's last streamed
  save, and the owner is told (Remote computers).
- Placement knows each box's measured upload speed and places by spare
  upload, under the owner's upload cap (default about 20%).
- Box owners can opt out of hosting for others (The box owner's view).
- The half rule (David, 2026-12-23; it replaces 60%): with My hardware only
  a member may reserve at most half of the whole cores and memory of all the
  boxes they added, in total (not of the room a box gives
  computers). The limit is on the total alone: no even spread and no share of
  each box. One computer may take all of it on one box that has the room, and
  the others are then the fleet's. Which box takes how much is bounded only by
  its room (all its memory less 4 GiB, each core promised at most twice): with
  two 24-core boxes, 24 cores in all, on one or both. Asked more than any box could take, the answer
  says the most the largest can. What the controller
  puts on the owner's box by itself (Any box) does not count against it, only
  against the allowance. Past the half a new reservation is refused in words;
  where the room is taken, the answer is "no room right now", and nothing
  running is stopped for a reservation. One already above the half stays until
  it is changed: it may shrink, not grow. Every active box of theirs counts
  here, in the signed inventory or not, at its signed size. The number is a
  fleet setting (`pinPercent`).

## Allowance

(David, 2026-12-23: at least one whole machine of their own, running
somewhere, for everything a member has added.)

- A member's allowance in all is the full cores and memory of every box they
  have added, summed, and never less than 2 cores and 4 GB, box or none.
- A box counts while the controller sees it working: in the signed inventory
  (all that is genuine until boxes attest), active, and heard from within 7
  days (proposed). Its size is its signed release's, never what it says: the
  whole machine, or for an older release the share it gives computers (none
  for a box that hosts none).
  When it stops counting, nothing running is stopped; new things are refused
  until what runs is under the allowance again.
- What a member runs counts against it, on other people's boxes and on those
  of their own that are counted. What may run on other people's boxes is the
  allowance less that, and less what they chipped in. What runs on a box
  that does not count is not held against the allowance, which it is no part
  of.
- On their own boxes only room limits them: My hardware only at the half rule,
  Any box without a further limit. An organisation's sum of its own boxes is
  not built, and a box whose owner opts out of hosting for others (not built)
  is not to count.
- The fleet gives each box less 4 GiB of memory and promises whole ones, so it
  can be full: a new thing is then refused, and nothing running is stopped.
  Memory is never overbooked.
- The two ways to use it on others' boxes (metered is not built):
  - Always on, best for web hosting: reserved cores and memory, and "we
    promise this will not go down" (copies in different homes, automatic
    failover). Paid on others' boxes with anonymous one-time tokens, so no
    Worker sees which boxes hold one member's copies.
  - Metered: the same value as vCPU-minutes and memory per month, to spend
    flexibly, with a cap on how much runs at once.
- No open fair share: one member could swallow it whole.
- Computers, sites, previews, workers and databases all draw from the same
  allowance.
- Chip in (decided 2026-12-08): any member with access to a site or a game
  server can give it part of their allowance, and take it back at any time;
  a site or server that then falls short warns, then stops (a game server
  with its world saved). The owner sees who chipped in, others only the
  total. Guests cannot chip in (games.md, Chip in).
  What is given leaves the giver's own allowance and never passes it; the
  thing's pool is its owner's share plus every chip-in
  (`placement::chip_in_allowed`, `kept`, `pool`; a guest's access never
  counts as access for giving).
- An organisation's own boxes are unlimited for it. On other people's boxes
  its pool is the allowance its members contribute; creating organisations
  gives no extra allowance.
- Every number (cores, memory, the metered value, the at-once cap) is in the
  fleet settings, an admin-signed config, easy to change as the network
  grows.

## Isolation and abuse

- One VM per workload: each site copy, database, worker and computer in its
  own VM, as CI's jobs (ci.md, Job isolation). The VM is the security
  boundary.
- Network rules for hosted code: the open internet, except
  - the box owner's home network and the box itself,
  - port 25,
  - scanning, held down by scan and rate limits.
- Crypto mining is forbidden, stopped three ways (decided 2026-12-08):
  - mining pools' domains, addresses and protocol ports are blocked;
  - detection flags suspected mining to admins, who suspend or ban;
  - the terms of use forbid it.
  There is no burstable-CPU throttling.
- Video and large files: a site cannot serve video, or any file over
  25 MiB. Site traffic goes through Cloudflare's tunnel, under its CDN
  terms, which restrict a Free plan used to "serve video or a
  disproportionate percentage of pictures, audio files, or other large
  files", and put the whole account at risk. 25 MiB is Cloudflare's own
  per-file limit for its free hosting (Pages and Workers static assets). A
  refused file says so, in Cloudflare's terms.
- Terms of use for hosting, accepted the first time a member hosts.
- Reports: commonty.org/report and abuse@commonty.org, both to the admins.
- One-tap admin suspend: the site shows a suspended page, its owner is
  notified, and a ban follows the account rules (accounts.md, Bans and
  download access). Abuse is attributed to the member who submitted the
  workload, not to the box's owner (accounts.md, Ownership and moderation).
- Automatic checks: Google Safe Browsing and a phishing-kit scan; a hit
  suspends the site until an admin reviews it.
- A notice-and-takedown process.
- Not done for now, while Commonty is invite-only: registering a DMCA agent
  ($6 for three years). Accepted for now: the domain's reputation risk
  (Safe Browsing listings, mail).

## Secrets

Per secret or per site, one of three tiers (decided 2026-12-08). The UI
says plainly what each protects.

- Allowed on other hardware: the raw secret goes only to boxes that prove
  with their TPM they run genuine Commonty. Each box gets its own variant
  of a credential where the provider allows it, decoy keys sit beside the
  real ones, and rotating is easy.
  - Protects against software attacks on the box: a tampered OS gets
    nothing.
  - Does not protect against a determined owner with physical access: AMD
    firmware TPMs fall to about $200 of glitching gear (faulTPM), and a
    discrete TPM's bus can be sniffed. Variants and decoys then say which
    box leaked it.
  - It protects keys, not data in flight: the box still sees what the site
    handles.
- Allowed with broker: the key is on no box. An egress broker in the
  controller Worker swaps placeholders for the real credential on outbound
  calls. Where the provider supports it, short-lived logins through OIDC
  instead (AWS, GCP, Azure, OpenAI, Postgres 18), from the CI issuer
  (ci.md, Secrets). Stripe webhooks, session signing and OAuth code exchange
  are done off-box.
  - Protects the secret itself: it cannot be copied and used later or
    elsewhere, and leaving or being evicted ends access at once.
  - Does not stop the box using what the broker allows while the site is
    placed there, or seeing the responses.
- Only my hardware: the secret, and so the site, runs only on the member's
  own boxes. Protects against other owners entirely.
- Secrets are per environment: production's never reach previews unless the
  member chooses (Environments and previews).
- The default tier (decided 2026-12-08): the broker where the service
  supports it, otherwise Only my hardware.
- The same tiers, built once, are CI's secret modes too (ci.md, Secrets).

## Files, buckets and Git

- Computers and sites are limited devices with granted access: each holds a
  limited key (limited-keys.md), which lends it part of what its member may
  do on the ladder (accounts.md, Access). They reach only what it names.
- Nothing is stored unencrypted. A public bucket is still encrypted at
  rest; public means anyone may get its key.
- S3 is an API on top of Files, not a separate store: a bucket is a Files
  folder.
- Granted Files folders and Git repositories follow the three secret tiers
  (Secrets).

## Deploying

- Deploying is CD. Site deploys, previews and deploys to remote computers
  are CI/CD workflows (ci.md), not a separate mechanism.
- Where a deploy job runs follows its secrets' tiers (decided 2026-12-08):
  a job whose secrets all use the broker runs on any box, one with secrets
  allowed on other hardware on any attested box; only an Only my hardware secret keeps it on the member's
  own boxes. A member with no box deploys through the broker.
- A site gets a default deploy workflow, which the member can change.

## Environments and previews

- Production is the repository's default branch, whatever its name, and can
  be changed. No branch name is ever assumed.
- Any branch can map to any environment.
- Every pull request gets a preview: members-only by default, optionally
  public or behind a password.
- Secrets are per environment; production's never reach previews unless
  chosen.
- A preview's database starts from a backup or empty.
- Deploys have no downtime: the new version takes traffic only once its
  health checks pass.
- Instant rollback to any of the last 10 deploys.
- Idle previews sleep.

## Scaling

- Load-driven: copies are added in seconds from snapshots, and removed after
  about 10 quiet minutes. Metered sites can go to zero.
- Per site: minimum, maximum and size of copies.
- Autoscaling can be turned off per site, for a fixed number of copies.
- Priority when room is short: always-on, then metered, then previews.
- Copies spread across homes by spare upload, placed by the boxes and the
  member's device, never the controller. Every box's tunnel is a front door
  for every site and forwards to a copy over the transport.
- Sites are stateless, with optional sticky sessions. Managed databases get
  a pooler.
- Remote computers only resize; they do not scale out.

## Background work

- Scheduled jobs, a platform feature: they wake a sleeping site.
- Extra process types, as in a Procfile. A worker never sleeps and has no
  web port.
- No queue service of our own: Valkey or Postgres add-ons with normal
  libraries.

## Addresses and domains

- Sites live one level under commonty.org for now:
  `name--member.commonty.org`; previews `pr-N--name--member.commonty.org`.
- The sites domain is a fleet setting, so David can move sites to a separate
  domain later without breaking anything: old addresses redirect.
- One wildcard DNS record, `*.commonty.org` (decided 2026-12-09, David):
  taken over from the old system when sites go live, as a declared record
  made by the deploy, never by hand. Explicit names (git., id., storage.
  and the rest) keep their own records, which take priority over it.
- Before any site goes live on commonty.org:
  - Commonty's passkeys move to their own RP ID (`id.commonty.org`), since
    a sibling subdomain could otherwise phish commonty.org passkeys.
    Existing test passkeys are made again, once, and the app's fallback to
    the old RP ID is taken out.
  - No domain-wide cookies anywhere, enforced by a test. The front door
    also drops any `Set-Cookie` from a hosted site that names a Domain, so
    no site sets a cookie for its siblings or for Commonty.
  - Official-looking names are reserved.
  - Abuse reports, takedown and phishing scanning work (Isolation and
    abuse).
- Members' own domains through Cloudflare for SaaS custom hostnames: 100
  free on the Free plan, then $0.10 each, so 100 is a hard cap and nothing
  is spent.
  - The 100 are shared fleet-wide, with a per-member cap (3 to start); both
    numbers are fleet settings.
  - The member is shown one DNS record, which is checked; the certificate is
    automatic.
  - An apex domain uses CNAME flattening or ALIAS where the member's DNS
    has it; otherwise `www` plus a redirect.
- Email on custom domains is a separate topic, later.

## Networking

- Site traffic comes in through Cloudflare Tunnel, with Cloudflare's cache
  in front. A site on several boxes uses free Tunnel replicas; credentials
  are rotated when a copy moves.
- No box opens a port for a site or a computer.
- One transport for everything box-to-box and app-to-box: iroh (decided
  2026-12-09, David). A node's identity is its existing signed box or
  device key; relays run on our own boxes; Cloudflare only helps nodes find
  each other. There is no WireGuard mesh, Nebula or Headscale.
- A private network per member, and per organisation: an IP layer on top
  of iroh, joining their computers, sites, databases, game servers and
  devices.
  - Each VM gets a tun device on its box (and each device one in the app),
    with a private address from the member's own range. IP packets travel
    between the member's nodes over iroh connections, as datagrams on one
    connection per pair of nodes.
  - Who may connect is the isolation: a node accepts a connection, and
    forwards a packet, only from nodes of the same member or organisation,
    by their signed keys; a packet whose source address is not the sending
    node's is dropped. Other members' and the internet's traffic never
    reaches it.
  - Names under `.internal` (`name.internal`), answered on each node from
    the member's own list, MagicDNS-style.
  - Placement keeps a site with its database in one home where it can;
    across homes, the iroh connection is direct, or relayed through our
    boxes, never through Cloudflare.
  - It is built on the transport's interface (a node's key, connect and
    accept by key, datagrams).
  - Three kinds of network (decided 2026-12-09): a member's own (their
    devices and everything they run), an organisation's (everything it
    runs, and the devices of everyone whose rung is Write or above who accepted
    it, accounts.md, Organisations), and a
    game server's (the server, and the devices of everyone who may join it:
    owner, managers, invited members, invited guests). On a game server's
    network each player reaches the server and nobody else; guests have no
    network of their own (games.md, Guests).
  - Addresses: each network its own IPv6 ULA /48, and an IPv4 /16 of
    100.64/10 where it does not clash with another network on the same
    node (IPv6 always works). A node's addresses come from the network and
    its name, so they stay put when a computer moves box.
  - A VM joins through a second virtio-net on a QEMU socket netdev, whose
    other end is the box's router: it answers for every other address of
    the network, so the network is on the VM's link and the VM needs no
    gateway, and it takes only IP packets. Nothing on that link reaches the
    box's own network stack, so the box and its LAN stay out of reach as
    the egress firewall keeps them out of the internet NIC.
  - On a device: an OS interface (TUN) per network once the member
    approves it; Android's VpnService; and where neither is available, the
    app's own network stack, for its own connections and port forwarding.
- Outbound: Isolation and abuse.

## VM engines

Decided by David, 2026-12-22 (ci.md, VM engines, for the engine type, the
per-box choice, the launch rules and the measurements): remote computers,
game servers and sites run on Cloud Hypervisor by default, QEMU kept. A
computer's engine is recorded with it when it is made and kept across
restarts (its disks are made for that engine); new computers take the
box's choice. How each part maps:

- The launch: `commonty_vmm::ch`, as a CI job's, with the computer's own
  user, unit and memory cap (`unit`, unchanged). Seccomp and Landlock on, no
  console, no display. The rescue console is the serial port as a socket
  in the computer's `vm` directory (`--serial socket=`), never a file.
  Nested virtualisation only where offered (`--cpus nested=on|off`).
- Control: QMP becomes Cloud Hypervisor's REST API on a Unix socket in the
  same `vm` directory, reached by the same pipe running as the computer's
  user, through our own small HTTP/1.1 client in `core/vmm` (requests
  `vm.power-button`, `vm.resize-disk`, `vm.add-net`, `vm.info`; bounded
  answers, a deadline each). No new library.
- Disks: Cloud Hypervisor reads no LUKS-encrypted qcow2. Each computer's
  disks move onto a ZFS dataset of its own, its own encryption root under
  the computer's key (root's, `keys/<id>`, as now), loaded while it runs and
  unloaded when it stops; root.qcow2 stays an overlay on the box's copy of
  the OS image, home.qcow2 a plain qcow2. Purge destroys the dataset and
  the key. A running computer's disks grow through `vm.resize-disk`.
- Save now: QEMU's dirty bitmaps have no Cloud Hypervisor counterpart. The
  freeze and thaw through the guest agent stay; between them the box takes
  a ZFS snapshot of the computer's dataset, and what changed since the last
  save is the raw incremental stream between the two (`zfs send -w -i`),
  already encrypted under the computer's key, chunked to storage. The copy
  out was not built on QEMU either (only the mark), so this changes the
  save's format before any save exists; **open** until that work starts.
- Internet NIC: passt as a CI job's, run as the computer's user, so the
  egress firewall by socket owner (its range of users) holds unchanged.
- Private networks: Cloud Hypervisor has no QEMU socket netdev, only tap
  and vhost-user NICs. Each NIC is a tap device made by the box (root) in a
  network namespace of the computer's own, with no address and IPv6 off, so
  nothing on that link reaches any network stack; its descriptor goes to
  Cloud Hypervisor by `vm.add-net` (SCM_RIGHTS), and the router reads and
  writes the other side through a packet socket bound to it in that
  namespace, one frame each (the router's link speaks frames, not QEMU's
  length-prefixed stream). The router's attach socket hands over the
  packet socket instead of a socket pair.
- Guest agent and game channel: virtio-serial does not exist there. Both
  move to vsock, the VM's own Unix-socket vsock (not the host-wide
  vhost-vsock): the box connects to the agent on a port and the runner to
  the game channel on another. This changes "a VM has no vsock device"
  (decided 2026-12-10 for SSH): **David to decide** before computers move.
  The other way, keeping the decision, is the agent on the serial port and
  no rescue console.
- Balloon with free page reporting, and the entropy device, as on QEMU.

## Logs and monitoring

Every feature here is on by default, and each can be turned off.

- Live logs, encrypted in storage, kept as long as the member sets.
- Request logs and metrics.
- Uptime checks, alerting through notifications.
- Error grouping.
- Visitor analytics, without cookies.

## Organisations

- An organisation owns sites, computers and databases in its space, reached
  through grants (accounts.md, Organisations).
- Its own boxes are unlimited for it, and are what My hardware only means
  for it.
- On other people's boxes, its pool is what its members contribute
  (Allowance).

## The box owner's view

- One number: the box's total contribution. No breakdown by type.
- Opting out of hosting for others is phrased as the reason, such as "My
  internet plan doesn't allow servers".
- An upload cap, default about 20%.
- The half rule (Where things run). David rejected a reward for
  contributing.

## CLI, API and import

- The `commonty` command: `site`, `computer` and `db` commands.
- The same API the app uses, authorised through the app. No long-lived
  keys.
- Import reads `vercel.json` and `netlify.toml` (redirects, headers, crons)
  and takes an uploaded `.env`.

## Cloudflare free-plan limits relied on

Checked 2026-12-08.

- Custom hostnames for SaaS: 100 included on Free, $0.10 each after
  ([plans](https://developers.cloudflare.com/cloudflare-for-platforms/cloudflare-for-saas/plans/)).
- Per-file limit for Cloudflare's own free hosting: 25 MiB, for a Pages asset
  ([Pages limits](https://developers.cloudflare.com/pages/platform/limits/))
  and a Workers static asset
  ([Workers limits](https://developers.cloudflare.com/workers/platform/limits/)).
- CDN terms on Free: "serve video or a disproportionate percentage of
  pictures, audio files, or other large files" may be restricted
  ([service-specific terms](https://www.cloudflare.com/service-specific-terms-application-services/),
  Content Delivery Network). Tunnel public hostnames are under these terms.
- Workers Free: 100,000 requests a day
  ([Workers limits](https://developers.cloudflare.com/workers/platform/limits/)).
- Tunnel: 1,000 tunnels per account and 25 replicas per tunnel
  ([account limits](https://developers.cloudflare.com/cloudflare-one/account-limits/)).
- DNS records per Free zone: 1,000 for zones made before 2024-09-01, 200
  after ([DNS records](https://developers.cloudflare.com/dns/manage-dns-records/)).
  Sites use one wildcard record.
- Google Safe Browsing: no cost, non-commercial use only
  ([usage limits](https://developers.google.com/safe-browsing/v4/usage-limits)).

## Order of building

1. Prerequisites: passkeys on their own RP ID; the test that no cookie is
   set for the whole domain.
2. Remote computers.
3. Sites, with the abuse controls they need before going live (reserved
   names, reports, takedown, phishing scanning).
4. Databases.
5. The rest: scaling, background work, custom domains, monitoring, the
   private network, import.

## Open

Inferred while writing this page, not yet decided with David:

- The metered numbers and the at-once cap.
- How a member contributes to an organisation's pool, and whether it comes
  out of their own allowance.
- Whether a computer's disk counts against the member's storage limit, as
  the earlier remote-computer design said.
- Whether Safe Browsing's non-commercial terms fit Commonty, or Web Risk is
  needed.
- Mining detection: what it measures.

## Built and not yet

Built:

- Passkeys and security keys at their own relying party, `id.commonty.org`
  (accounts.commonty.org is the old system's). A key made for commonty.org
  signs in once, is made again at id.commonty.org, and its old way's
  removal is asked (accounts.md, Signing in). The fallback goes before sites
  go live.
- `tests/cookies.py` (the `cookies` check): no cookie anywhere is given a
  Domain, and every cookie is named `__Host-`.
- Reserved site names and the address rules (`core/compute/core`, sites):
  the usernames' reserved words and stems, and words a sign-in or payment
  page would use (login, verify, account, wallet...), read through
  look-alike digits; at least 3 bytes, so no label has "--" at its 3rd and
  4th bytes; short enough for a preview's label.

- The placement and allowance rules (`core/compute/core`, placement):
  where a computer, site or database may run (My hardware only never
  leaves the member's boxes; another owner's box must be attested genuine
  and hosting for others; a leaving box takes nothing), the half-of-their-boxes cap
  per box, the two allowance modes and their charge (standby and own
  hardware free), and chip-in. The numbers are fleet.json's `compute`.
- The egress rules (`core/compute/core`, egress; `os/services/compute`):
  the open internet only. Refused: the box's own addresses, LAN and WAN
  (loopback too, which is where a guest's 10.0.2.2 lands); the home's
  networks whatever addresses they use (every on-link route, IPv4 and
  IPv6, kept in sync as the box's routes change); broadcast, multicast and
  anycast; private, link-local, CGNAT and the fleet's 100.64/10,
  documentation and other non-public ranges; port 25; stratum's ports and
  the mining-pool address sets. The nftables table is generated from the
  same lists and matches the sockets of the computers' users. The
  `compute-egress` VM test checks it with a LAN on a public-looking range
  and a global IPv6 prefix, and a network joined later.
- Proved in Lean (`proofs/model/Compute`): My hardware only stays home;
  others' boxes are genuine and willing; leaving boxes take nothing; pins
  stay under the cap, so 40% of every box stays the fleet's; chip-ins stay
  within the giver's allowance; one workload per VM and one VM per
  workload on a box; a VM reaches only the public internet.
- The VM (`core/compute/box`): a computer's saved settings, checked; its
  LUKS-encrypted root disk on the chosen OS image and its own /home disk;
  growing; the QEMU command (KVM, no display, no console file, user-mode
  networking under the egress firewall, a QMP socket, the guest agent, the rescue
  console as a socket, nested virtualisation only where offered); save
  now's freeze, dirty-bitmap mark and thaw. Each computer's QEMU runs as
  its own user from the box's range, never shared, in a transient unit
  confined to its own files with `-sandbox on`. No vsock: the box offers
  nothing on the host-wide vsock (no vhost_vsock, no sshd-vsock), and a
  VM has no vsock device.

- The box's computers service (`core/compute/box`, host and order;
  `os/services/compute`): `commonty-compute-box serve` takes orders on a
  socket only root reaches. Each order is an envelope the controller signed
  for this fleet, this box (`compute/box/<id>`) and its epoch, with a
  sequence above every order taken before, kept before the work starts, so
  none is taken twice. Create, start, stop, save now, resize (a running
  computer's disks grow at once, its cores and memory at the next start),
  rebuild (a new system disk, another OS if named, /home kept unless
  wiped), delete to Trash, restore and purge. Each computer gets the lowest
  free user of the box's range, held while it is in Trash and freed only by
  purge (64 users by default, so at most 64 computers a box); its disk key
  is root's, copied to its tmpfs only while it runs. An order cut short (a
  power cut between the disks and the record) ends when it is asked again:
  a step already done counts as done. A rebuild writes the record with the
  new system disk before the old one goes and before the start: before that,
  a start or a rebuild begins from the disk set aside, whatever lies beside
  it, and after it from the new one.
- One lock over the record, held only to check an order and to write down
  what it did; the work runs outside it, one order at a time per computer,
  so a slow or hostile guest holds up only its own computer. Every talk
  with a guest (QMP, the guest agent) has a deadline and a cap on
  what it passes over.
- Root works only in directories that are root's, creating files without
  following links and handing them over by descriptor; the computer's user
  owns one directory, its sockets, which root never opens: QMP, the agent
  are reached through a pipe running as that user, and qemu-img
  runs as that user in a confined unit, after a check that the disk names
  no external data file and only the backing file the box gave it.
  Its OS image is copied once into the box's own images, since a disk names
  its backing file by path. A box restart starts again what was running;
  the service's restart leaves computers running.
- The first-boot seed (`seed.rs`, cloud-init NoCloud): the owner's login
  (no password, sudo) with only the type and key of each SSH key, public
  DNS (Cloudflare's and Quad9's: QEMU's relay would ask the box's
  resolvers, which are refused), /home on the second disk, made once and
  kept by rebuilds, and a static NIC on each private
  network the computer is on, its internet NIC by DHCP. Written as
  JSON, so nothing a member names can change its shape.
- The NixOS image (`core/compute/images`), with the guest agent, sshd and
  /home built in; its NICs from the seed. The Ubuntu, Debian and Fedora images beside
  it ([images.md](images.md), Other systems for computers).
- A computer's private networks (`attach.rs`, `qmp::start`): its saved
  settings name each network and its node there (`name.owner`, at most 4,
  one NIC each). At start the box asks its network service's attach socket
  (commonty_network::vm) for each: the settings go in the seed, and QEMU,
  started waiting (`-S`), takes its end of each link over QMP (`getfd`,
  then a socket netdev and a virtio-net NIC on a waiting PCIe port) from a
  helper running as the computer's user, which then lets the guest run
  (`cont`), all in one QMP session: a second session opened just after the
  first closed was at times never greeted by QEMU. A node the
  records do not place on this box is refused, and so is the start. The
  attach socket's group is the compute service's.
- Proved in Lean (`proofs/model/Compute/Box.lean`): orders are taken in
  strictly increasing sequence, so never twice; no two computers on a box
  share a user, and each user is the range's; disks only grow.
- The `compute-boot` VM test (`compute-boot-ubuntu`, `-debian` and `-fedora` the same on theirs): the controller's orders make and start a real
  NixOS guest on its owner's private network; SSH from her laptop to
  `craft.alice.internal` over it, and from inside, the internet answers while
  10.0.2.2, the box's LAN and WAN addresses, its home's LAN, port 25 and a
  mining port do not; then save now through the guest agent, a service
  restart, a socket swapped for a link by the computer's user (refused),
  rebuild keeping /home, resize, a node not placed on this box refused, a
  second computer's own user,
  Trash and back, a forged and a replayed order.

- The private network's core (`core/network`, `commonty-network`): the
  networks from the records (`records::networks`: members', organisations'
  by the ladder, game servers' with guests from the ledger), the admission
  rule (`rules::admit`: a packet only from the key that carries its source,
  only to a node it may reach), addresses, `.internal` names answered on
  the node (`dns`), the router on the transport (`ALPN`
  `commonty/net/1`, datagrams with a stream for what a path will not take
  whole; a refresh of the records closes every connection the new ones do
  not allow), the OS interface (`tun`), a VM's link with its attach socket
  (`vm`), and the app's own stack with port forwarding (`userspace`,
  smoltcp, with the congestion control Linux has: a window sent whole is
  dropped at the peer's queue of 64 packets). Placements are the controller's signed word
  (`book::Placement`, `commonty network placement v1`, at most two days).
  Proved in Lean (`proofs/model/Network/Admission.lean`): nothing from a
  key that carries no node; the source is always the sender's own node; a
  player reaches only the server; someone the users log dropped, or a
  guest whose grant was revoked, is never heard. The `network-vm` test:
  two homes behind NAT, VM to VM by name, a Postgres standby replicating
  across homes, a laptop through its TUN and a tablet through the app's
  stack, a guest held to its server, a stranger refused, a removed member
  and a revoked device cut off at once. Nothing in it is placed by hand:
  the records' sources (`privnet issue`: a real users log, chains and an
  access record from the users Worker's logic, the guests ledger under the
  names key, placements under the controller's key) tell box1's feed
  socket; box2 and every device get them over the feed and check them.
- The records' delivery (`core/network`, kept): the signed records reach
  boxes and devices over the live change feed (feed.md, a `Records` frame
  either way), and the feed only carries them. Each is checked on arrival
  by its own signer's rules and kept only when newer: the users log a page
  at a time (`check_more` on from the log held), account chains
  (`replaces_valid`, at the root the log holds), organisations' access
  records a page of changes at a time (folded with the names key's word on
  each place), the guests ledger signed whole by the names key (a higher
  version replaces it), and the controller's placements (its signed `seq` orders them,
  kept as a high-water mark on disk after one runs out, and a `gone`
  tombstone, said for at least two days, ends one). Malformed or small-order signer keys sign nothing;
  signatures are checked strictly. A box keeps everything and passes what it
  kept to the other boxes; a device is sent the log and only what makes up
  its own networks. Kept on disk and checked again when read. Tests
  (`tests/kept.rs`, a real users log, chains and access record): forged and
  stale records refused with nothing changed, a removed member and a revoked
  device off every network at once, records device to box to box to device
  over the feed. Proved in Lean (`proofs/model/Network/Delivery.lean`): a
  forged or stale record changes nothing; whatever arrives, from whoever,
  everything held checks; what is held for a subject only gets newer.

- Which boxes host computers (`os/services/compute/capability.nix`,
  decided by David 2026-12-12: from a box's facts, never by hand): an x86
  box with 12 GiB or more. A box offers itself whole, less 4 GiB of memory:
  1.5 GiB for the base system and the kernel, 2 GiB for storage and its
  repair (the least storage works in) and 0.5 GiB for the ZFS cache at its
  floor; the same at every size. These are sums of the configured floors, not
  yet measured on a box. Storage's 2 GiB are protected (`MemoryMin`). Each
  core is promised at most twice, and computers weigh less than storage, so
  the box's own work comes first. The release names it in the box's signed
  capabilities (`compute`, `compute-cpu:<thousandths>`,
  `compute-memory:<MiB>`, and `compute-shared`: CI jobs take from the same
  room). KVM and the OS images
  it has built the box reports as what it sees on itself
  (`Observed.compute_images`).
- The OS images are built on the box, not shipped in releases (David,
  2026-12-12): `commonty-compute-images` (`os/services/compute/images.nix`)
  builds `checks.<system>.compute-image-nixos` from the revision in
  `core/compute/images/pin.json`, as CI's runner images are built: at idle
  priority, on one core and in 3 GiB, every six hours and after boot, only
  while a quarter of the disk stays free, never failing the unit. The ready
  image is `/var/lib/commonty-compute-images/<os>.qcow2`; the one before
  goes once the next is in, since each computer's disk has its own copy.
  Move the pin when the image recipe or what the guest expects of the seed
  changes.
- Who gives way (David, 2026-12-23). Computers and CI jobs share that room:
  the controller places neither on what the other holds, so a job waits and
  no computer is stopped for one, and a box's image builds wait while its
  computers leave too little memory free. A box whose room shrinks, or that
  updates later than others, keeps what runs; only new placements see its
  room. Under pressure storage wins: each computer runs in
  `commonty-computers.slice`, inside the services' slice, with less CPU and
  IO than storage, and is what systemd-oomd and the kernel take before it (a
  CI job before a computer).
- The controller's placement (`core/control/worker`, compute.rs): a
  member's device asks `computer-create` (the app's settings, an id it
  made, a name on the private network, the login and SSH keys). The
  controller picks a box: one that hosts computers, has KVM and the image,
  and may run it by the member's choice. That means the member's own boxes
  always. Other people's boxes count only for Any box, and only the fleet's
  own (the admin's pinned inventory) for now, until boxes attest. The box
  needs room for what runs there (QEMU's own memory included), My hardware only
  within the half rule, and on others' boxes the always-on allowance
  (the deployment's `compute`, fleet.json's numbers). The member's own box
  comes first, then the most memory free. It places the computer on the
  member's network as `<name>.<member>` (network.rs) and keeps a create
  and a start for that box, each with the box's next count.
  `computer-change` starts, stops or deletes it (a delete ends its
  placement with a tombstone), restores it from Trash (stopped, on the
  network again) or purges it, and `computers` lists them.
- CI jobs and computers share one room on a box whose release says so
  (`compute-shared`): neither a computer, a game server nor a job is placed,
  started or resized onto what the others hold, so that memory is not promised
  twice. Nothing running is stopped for it. A box whose release does not say
  it is placed on as before.
- A box's agent asks `compute-orders` past the last order it handed on:
  on the `compute-v1` hint, hourly, and again after each order. It gets at
  most four, signed afresh for that box and epoch to last two minutes. It
  hands them one at a time, on a thread of its own, to the compute
  service's socket (group `commonty-compute-orders`, the agent's only).
  Orders wait a day at most; nothing is written per ask (cost.rs
  `ROWS_PER_COMPUTE_ASK = 0`, and 6 rows per `computer-create`, measured in
  `controller_rows_written_a_day`).
- What came of each order (built 2026-12-12): the agent hands an order on
  and tells the controller the compute service's answer with its next ask
  (`compute-orders`' `done`: each order's count and the box's error, if
  any). A failure is told at once; successes wait until every order that
  waited is handed on, so a computer made and started is one write
  (`ROWS_PER_COMPUTE_REPORT`, measured 3). An answered order leaves the
  waiting. A failed create marks the computer unmade (nothing to start;
  deleting it touches no box), a failed start leaves it stopped,
  and the box's words are kept on it (at most 200 bytes) until an order of
  it succeeds, so the record never says running when its box could not
  start it. The agent fails closed: only the service's own answer, or
  what the box's status shows, counts as done. A refusal is checked against
  the status (a purge of a computer the box never had is what was ordered);
  an order the box took already (`stale`, the agent asked again after a
  restart) or one the service never answered is judged from the status
  alone, and told as `unknown` when that cannot be, or when the status
  cannot show the verb. Only a definite refusal of a create marks a computer
  unmade, an unknown one only says it is not running, and an order of it
  that succeeds clears both. A purge always goes to the box. The list shows each computer's order still with its box
  (`pending`), its failure, and whether it is unmade or purging.
- Purge (built 2026-12-12): only from Trash. The box frees its disks, key
  and user; the controller forgets the computer once the box says it did,
  and keeps it, in Trash, when the purge failed. It removes the disks from
  Trash and from the computers both (a restore cut short leaves them back
  there under a record still in Trash), and only once nothing of the computer
  runs.
- The `compute-storage` VM test: the real storage service (its router and
  attach socket, handed to the compute service's group) beside the real
  compute service; two computers on their owner's network, one reaching
  the other's SSH by its `.internal` name through the guest agent, a
  purge that frees the disks and the user, and a new game server that comes
  up on the games image, its runner answering.
- The app's Computers pages (`app/web/screens/computers`,
  `app/tauri/src/computers.rs`, the window's `computers` command; the
  design David approved on 2026-12-15): a full-width grid of cards, each
  with its state, its OS and box, CPU, memory and disk bars from its box,
  and its `commonty computer ssh <name>` to copy; Trash folded at the
  bottom. Game servers are VMs too but never shown here: the controller
  keeps each one's `kind` (`computer` unless Games made it). New computer
  is a popup (kit `popup.js`, the page under the header dimmed and
  blurred): a name, the image (a list of `{id, name, base}`, NixOS for
  now, where the shared image library's picker goes), cores and memory as
  any amount up to what one box has room for now, one Disk (the system
  disk is a quarter of it, 8 to 32 GB, the rest /home, so a reset keeps
  the files), and Any box or My hardware only; Any box says, in one line
  kept in kit `words.js`, that computers on other members' boxes are less
  secure, and so does a computer's page when it runs on someone else's
  box. A computer's page: its state with uptime, Restart, Stop or Start,
  and a menu with Reset system, keep my files (a rebuild keeping /home)
  and Delete to Trash; a Connect panel with the command, Open terminal
  (the person's own terminal running the command: `$TERMINAL`, the
  system's default, then the usual ones; Terminal on a Mac; the app's own
  where there is none, or where Computers settings says so) and its
  `.internal` name; Now, its CPU, memory, system and home disk every four
  seconds; and Activity. The last numbers are drawn at once with their age
  (kept on the device, sealed to its key, written at most once a minute),
  then each box's as it answers, waiting for neither the controller nor
  another box. A share under 1 % is said as such, never 0, and a number
  the box did not give is said to be unknown. Each call to the controller is signed by the
  device. The SSH key a computer lets in is the creating device's own,
  made in the app and kept sealed to the device key.
- Computers settings and a computer's own (`screens/computers/settings.js`),
  in Settings' layout: sections on the left, the picked one's rows on the
  right over the window's width. New computers: the size, system and place
  the form starts with, kept as the device setting `newComputer`. Access:
  where a terminal opens, this device's SSH key, and when each computer was
  last opened from here (the controller does not say whose key one lets
  in). Allowance: what is free on other people's boxes, from the
  controller's `games` answer, and each thing that takes of it: computers,
  running game servers less their chip-ins, and chip-ins given. A computer's: name, system, state,
  box, whose hardware, its size with what is in use, its addresses, reset,
  and Delete or, from Trash, Restore and Purge. The controller takes no
  change of a computer's name, size or keys, so the page shows them only.
- The room for a new computer (`compute::Computers::room`, in the
  `computers` list's `rooms`, by OS, from only the boxes that hold its
  image; `room` is NixOS's alone, for apps up to 0.14): for Any box and for My hardware only, the
  most cores and memory free on one box by the same rules as placement
  (its room, the pin share on the member's own boxes, the always-on
  allowance on others'), and that box. A computer of exactly that size is
  placed there, and one a quarter core or a MiB larger is not (tested).
  `computer-change` also takes `restart` (a stop and a start) and
  `rebuild` (a new system disk, /home kept).
- A larger disk (built 2026-12-28): `computer-change` with `resize` and
  `disk`, the whole disk in bytes (whole GiB). It only grows; the system's
  part and /home's follow the rule for a new one, neither ever smaller, and
  cores and memory stay. One order goes to the box, which grows both disks
  at once and never restarts for it: the guest grows its filesystems as it
  starts. The app shows "after a restart" while the box's own events have the
  resize after the last start (a reboot inside the computer is not seen
  there). Until the box answers the old size is kept beside the new one: a
  refusal puts it back (`resizeFailed`, with why in `failed`), no word of it
  keeps the larger, as game servers do. One whose sizes the controller does
  not know (made before it kept them) cannot be grown.
- Room for disks: disks take space on the box only as they fill, and a new
  computer is not measured against it. A box may say how much is free
  (`Observed.compute_free`, GiB, two digits, looked at once an hour at
  most, as each change is a write at the controller; the engine keeps it by box in `compute_free`): growth past it is
  refused. A box that says nothing is not asked.
- Game servers (built 2026-12-19, games.md, Built and not yet): placed by
  the same controller on the `games` image, from the same allowance; what
  a member chipped in to another's server leaves their own allowance, for
  computers too.
- What a computer is doing now (built 2026-12-15): the device dials the
  box its computer runs on with ALPN `commonty/compute-now/1`
  (`commonty-storage-net` `compute_now.rs`) and names its node. The box
  answers only a device key that carries a device of the member whose
  network the computer is on, by the private networks' signed records it
  already holds, for a computer this box carries; it asks the compute
  service's `now.sock` (group `commonty-compute-now`, the storage
  service's only), which answers by that node: running, since when (its
  unit's start), CPU as a share of its cores (its cgroup's `cpu.stat`),
  memory (its cgroup's `memory.current`, never past its size), / and
  /home from the guest agent's `guest-get-fsinfo` (never beside an
  order's own talk with the guest), and its last 20 events. Events are
  kept on the box's record: created, started, stopped, rebuilt, resized,
  trashed, restored, failed with the box's words, and a start after the
  box came back as `box-restarted` or, when it booted into another
  system, `box-updated`. An answer is given again for 2 seconds, at most
  8 asks at once. This box need hold nothing of the member's account: a
  key it lets in only for the private networks may also open this ask and
  a game server's (`game.rs`), which check it against those records, and
  nothing else. The page adds this device's own connections
  (`computers.connect`, the last 10 per computer, in the device's folder).

- Game servers on a box (built 2026-12-19, games.md): a computer whose OS
  is `games`, its image `games.qcow2` built by boxes like NixOS's
  (`compute-image-games`: the game guest on what every computer's image has,
  `core/compute/images/computer.nix`; no login, no sshd; the runner's state
  and the server's folder on /home, so a rebuild keeps them). Its QEMU has a
  second virtio-serial port, the game channel, and nothing else differs. The
  owner's settings for it are kept root-only beside its disks (`game.json`);
  its spec is made from them and the bundled catalogue and given to its
  runner whenever the runner says it has none, which is after each start.
  The box reads each running server's status every 5 seconds, each on a
  thread of its own with a 5-second deadline, a server that keeps failing
  looked at less often (up to a minute); when its runner says auto-stop
  stopped the game, the box copies the newest backup out beside the disks
  (at most 2 GiB in 10 minutes, 4 MiB pieces, a copy not finished
  removed), shuts the VM down and marks it asleep (event `asleep`). The
  settings and the copy are sealed (XChaCha20-Poly1305, each copy's piece
  alone, bound to its server, save and place) under a key derived from the
  computer's disk key, and opened only to make a spec or serve a piece; a
  rebuild that wipes, or leaves `games`, removes them first and fails,
  with no disk touched, if one cannot be removed. Asleep, the owner's word
  stays running, so it keeps its room, but a box restart does not start it. A wake starts it (`woke`); an
  owner's stop or start clears asleep.

- Wake on a player's packet and the app's way to a game server (built
  2026-12-19): the router calls its wake (`Router::set_wake`) when a packet
  it admitted is for a node it carries with no port attached, at most once
  a node every 5 seconds (`router::WAKE_EVERY`), and drops the packet as
  before, so the first try may time out while the server boots. On a box
  the storage service wires it to the compute service's `wake.sock`
  (`compute_wake`, `commonty.storage.computeWake`), for game servers only.
  A device reaches a server's runner with ALPN `commonty/game/1`
  (`commonty-storage-net` game.rs), answered only for a key that carries a
  device on that server's network here, and only with what its place
  allows (`records::game_place`, from the records the box holds: the owner
  and managers everything, players and guests status, players and mods;
  the server's credentials to its owner only); the asks go to `game.sock`
  (`compute_game`, `commonty.storage.computeGame`). Two asks at once a
  connection, 300 a minute, an ask at most 8 MiB.

Backups of a computer (`app/computers/src/saves.rs` and `kept.rs`, the
box's side `core/compute/box/src/saves.rs`):

- Every computer's two disks are saved once a day, and on Back up now, into
  its owner's own storage. The owner's app does it, as it does game worlds:
  it takes the copy from the box over the private connection and saves it.
  The box never has a key to the storage, and no new key or reader exists.
  So a day passes without a save when none of the owner's desktops and
  laptops is on and unlocked; a phone saves only when asked, for a first save
  is gigabytes.
- The asks go with `commonty/compute-now/1`, as `{"node", "id", "save": {...}}`
  (the id, as a namesake may lie in Trash), answered only for the owner's own devices (`compute_now::may_ask`).
- One moment: the guest's filesystems are frozen through its agent, QEMU
  begins a copy of what changed since the last save beside the disks
  (`blockdev-backup` by a persistent dirty bitmap of 4 MiB), the guest is
  thawed. A stopped computer's disks are copied by a QEMU with no machine. A
  guest without an agent is saved as after a power cut. Where the bitmap is
  gone (a power cut, a reset system) the whole disk is listed, each piece with
  its hash, and only the pieces storage has not are taken.
- In storage, `.commonty/computers/<id>/`: `packs/<name>`, up to eight pieces
  of 4 MiB in one file, named by what is in it, written once and never
  changed; `saves/<time>-<save>.json`, which names each disk's pieces by hash
  and where each is (a piece not named is zeroes). The list is written last, so
  a save cut short is not there, and the next one goes on from its packs. Its
  time is the device's: a box's clock may be wrong. A pack is always more than
  4 MiB, for every device fetches the apps' smaller files by itself.
- Pieces of the save before are used again only where their pack is in
  storage; one missing makes the next save whole.
- A copy or a restore is not begun where it would leave the box less than a
  tenth of its disk free (20 GB at least), and nothing is saved
  that would leave the member less than a tenth of their storage free.
- Going back stops the computer, saves it as it is, writes new disks beside
  the old, reads every piece back, and only then changes them over; the old
  disks stay until the next save is in storage. The device's PIN is asked
  first. No new disk is made before the save of what is there has left the
  device, nor when the computer was used since that save; a start gives a
  restore up. A finished one is remembered, for an app that did not hear so. A new computer from a save is
  made the same way, also when the first one's box is lost.
- The box keeps why the app stopped a computer until its next start. Should
  the app lock or go away, the next look of any of the owner's devices, a
  phone too, starts it again as it was and says so, or puts the save on a
  computer that was made for one.
- An order never waits long for a save: a save holds the computer for
  seconds at a time, and a stop, a start or a resize ends the copy, which is
  made again.
- Which old saves would go is worked out by storage's own rule
  (`saves::to_let_go`: all of 30 days, one a day for a year, then one a month),
  and nothing removes them (David, 2026-12-26: all are kept for now). The page
  says what they take, and its owner deletes one or all after being asked: the
  list first, then the packs no other list names, none while a list that stays
  does not read. They are deleted as any file is: storage's cleanup, which
  nothing starts yet, gives the space back. A purge keeps the backups and
  offers them for deletion.
- One device may delete while another saves. The one that saves looks before
  its list is written and again once it has heard the other devices, and only
  then lets the box drop its copy; the one that deleted looks once it has
  heard them. Each brings back, from storage's history, the packs a save that
  is there needs; the daily look does so for the newest too. A storage box
  that is away holds nobody up.
- Packs without a list, left by a first save cut short or by a delete cut
  short, are shown with what they take and go with **Delete all**. Nothing
  removes them by itself: another device may be writing the save they are of.
- Tried in `app/computers/examples/saves.rs`, which its test runs (both sides on real encrypted disks
  under QEMU, the box then lost) and in compute-boot (a real guest).

Opening what runs on a computer (`app/computers/src/reach.rs`, the page's
`reach.js`), on Linux and macOS:

- The app logs in itself, with the system's ssh, the account's key to the
  computer and the way over the private network (`keys.rs`, `Login`); no port
  of the computer or of a box is opened to anyone, and the box sees SSH.
- One login says every three seconds what listens there (`ss -Hltnp`): ports,
  and the names of the owner's own programs. What a computer says is read as a
  stranger's.
- Each port the person opens has a login of its own that carries that port and
  can run nothing (`ssh -N -L`). No connection is shared (`ControlMaster=no`,
  none of the person's ssh settings), the key signs only for the ssh the app
  started, by its process number, and its socket is gone once that is let in:
  another program of the same user can run nothing on the computer this way.
- A port is put on this device's 127.0.0.1 only when the person opens it, at
  the same number where that is free, and the browser is sent to 127.0.0.1,
  not to `localhost`, whose other address another program may hold. Any
  program of this device's user can meet the open port there, as with `ssh -L`.
- Disconnect, a lock or the app's end closes all of it.

The key to a computer (`app/computers/src/keys.rs`):

- Every device of the account opens every computer of it. A computer's SSH key
  is in its owner's storage, `.commonty/computer-keys/<id>/<key>`: `{v, seed,
  at, gone}`, sealed as every file of the account, written once and never
  changed or removed. `<key>` is the start of the public half's SHA-256;
  `gone` lists the devices that had left the account when it was made.
- A new computer gets a key of its own, stored before the controller is asked
  for the computer. One from before lets in the key of the device that made
  it: that device, on Linux or macOS, tries its key at each running computer
  that has none stored, once while it is unlocked, and stores it where it
  opens. One made on Windows or a phone, which have no SSH in the app, waits
  for "Let this device in".
- `commonty computer ssh` and Open terminal offer the newest three, the first
  (the one Reset puts back) and the device's own key, and the app signs a login
  by any of them, after the person's Allow as before.
- A key is stale once a device left the account after it was made: that device
  could read it. It has also left the owner's private network, and reaches no
  computer over it; the key is changed so that it is of no use by another way.
  The apps of the devices that stay, on Linux or macOS, unlocked, do it over
  SSH at their look every half hour:
  1. a new key is made and stored, unless a newer one is there already;
  2. with a key that opens the computer, of all it ever had, five at a login,
     the new one is added to
     `~/.ssh/authorized_keys`;
  3. a login with the new key alone is tried, and once it is known to be in
     storage's boxes,
  4. in a session that key opened, the stale ones are taken out, in one
     rename, and only if the new one is in what is written.
  Cut anywhere, a key that works is in storage and on the computer, and the
  next look goes on. Lines the owner wrote are left alone. Two devices at it
  each add their own, and neither takes out the other's.
- What the app alone does not close, until "Let this device in" is there:
  - **Reset** puts the key the computer was made with back, from the box's
    record, and so does a stopped computer's first start after it.
  - **Going back to an old backup**, or a new computer from one, brings the
    keys that were in `/home` then.
  - A stopped computer keeps its keys until it runs.
  In each the next look takes the stale key out again; until then only the
  private network keeps a removed device out. Stored keys are therefore
  never removed: the one Reset puts back must still open the computer.
- A computer whose first device is gone before it stored its key opens for
  nobody: see the next part.

"Let this device in" (designed, not built; it needs a box release after 0.49):

- For a computer no stored key opens, and to close the three gaps above. The
  person types the device's PIN, checked in the app as for going back; the
  box is told nothing of it. The app makes and stores a key as above, and
  goes on only once that key is on the storage's boxes: a computer never lets
  in a key that one device alone has.
- The app asks the computer's box, on the connection backups use
  (`computer_box_ask`): `{"keys": {"id", "set": ["ssh-ed25519 …"]}}`, one to
  five Ed25519 keys, no options and no comments. The box answers as it does
  for backups: only where the caller's device is the owner's in the signed
  network record it holds, never a guest's, an organisation's or another
  member's, and never on the controller's word. The controller is not asked
  and cannot ask.
- The box writes them to its record in place of `ssh_keys` first, so Reset
  and the next start use them. In a running computer the guest agent then
  sets them (`guest-ssh-add-authorized-keys`, `reset: true` never: it would
  take the owner's own lines; the keys the record had are removed with
  `guest-ssh-remove-authorized-keys`). Without a guest agent the answer says
  that they count from the next start with a new system.
- The app then proves a login with the new key before it says it is done.
  Activity shows "A device was let in" with the time, from the box's record.
- A controller, or anyone between, that holds back the newer record: the box
  reads the account's devices from its chain, which the account signs, and
  would go on with the older one it has, a removed device in it. So:
  - The asking app first gives the box what it holds itself: the account's
    chain, and the users log's records from where the box's log ends, as the
    chain's root may have moved. The box checks both as it does from the feed
    (`core/network/src/kept.rs`): valid by their own signatures and newer, or
    not taken; never back to an older one. Then it looks who asks. So the
    first ask of any device that stays shuts the removed one out at that box,
    whatever the controller does.
  - The device that removes another gives the same to each box that runs one
    of the owner's computers, at once and again at every look until that box
    says it has it. A box not reached yet is named beside the removal.
  - Left over: until one of the owner's devices has reached the box, a removed
    device that still has its key can ask that box. The box's record and
    Activity show what it let in, and the first look of a device that stays
    sets the box's keys to the account's own again. What was done on the
    computer meanwhile stays done: its owner goes back to a backup.
- What it cannot promise: our box software does nothing here without one of
  the owner's devices, but whoever controls a box can change any computer that
  runs on it, its keys included, as its disk is opened there to run it. Who
  must rule that out keeps the computer on hardware of their own.
- Tests before the code: another member's device, a guest, an organisation's
  member, a removed device and the controller are each refused; a removed
  device is refused by a box that has only the older record once one that
  stays has asked, and an older record sent never replaces a newer; the box is
  not asked while the key is not on the storage's boxes; a cut between
  record and guest; Reset after it lets in the new key and not the old; more
  than five keys, options, another key type and a newline are refused.

A desktop (2026-12-29; whether noVNC ships in the app is David's to say):

- **Open desktop** stands beside Open terminal, on Linux and macOS. A computer
  without a desktop says so, and **Install desktop** puts one there: Xfce and
  TigerVNC, from its own system's packages, about 1 GB. No image has one, so
  it needs no box release, and every computer made before can have it.
- The app does this by the login of its own that the key has (`keys.rs`,
  `Login`), which runs `app/computers/src/desktop.sh` there. The install is a
  unit of the computer's own system: it goes on when the app is closed, and
  its failure is told in that system's words. On NixOS it is a root of its
  own in the store (`~/.local/state/commonty-desktop`): the owner's
  configuration is not touched, and a Reset takes the packages, not the root,
  so it is installed again.
- **Desktop**, a switch where a computer is made, installs it without being
  asked again. A new computer cannot be logged in to until it has started, so
  the device that made it keeps the wish (`wished.rs`, sealed to its key,
  nothing in the account's storage) and begins the install once the computer
  answers. Closed or locked before that, the app goes on when unlocked.
- The screen is a socket in the owner's `/run/user`, for them alone. `Xvnc`
  listens at no port and at no abstract address, and X asks for a key; so
  neither the network nor another user there reaches it. It has no password
  of its own: who can open the socket is the owner. A program the owner runs
  there can, as it can read all else of theirs.
- The app joins the login's input and output to that socket. Here too
  nothing listens, so no other program on this device reaches it. The box
  sees SSH alone. A lock, or leaving the page, ends the login; the desktop
  and what is open on it go on until **End desktop**, a log out or a stop.
- noVNC 1.7.0 draws it, unchanged and pinned by hash (`app/web/vendor/novnc`).
- Text is carried from one clipboard to the other only at a press, **Paste
  text** and **Copy text**: whatever runs there may read and write its
  clipboard, and this device's holds more than what is meant for it.
- Not there: sound, a graphics card, and words written with an input method
  of this device (Chinese, dead keys): noVNC sends keys, so paste them.
  A film is poor by VNC; RDP or a stream can take its place behind the same
  button.

Not yet, in the order they are built (David, 2026-12-26):

1. Boxes building Ubuntu, Debian and Fedora from the shared library
   ([images.md](images.md), Other systems for computers).
2. One-click apps: a library of recipes that run in Docker on a computer,
   each pinned by hash, its data in the computer's backup.

The recipe format of 2 is designed here before it is built.

Also not yet: always-on's restart on another box by itself (a save is in its owner's storage, which only their devices read: they make it again from there), a computer that stops on its own (a crash, the guest's own
shutdown) told to the controller, SSH through the app on Windows,
the console and forwarding, the private network in the app (see Internal
notes), and everything after remote computers in the
order above.

## Interfaces for other services

Game servers (games.md) and later services build on these; they are kept
stable, and changes are noted here.

- `commonty_compute_core::placement`: `may_run(Choice, BoxFacts)`,
  `pinned`, `pin_allowed(capacity, pinned, request, pin_percent)`,
  `admit(Mode, Allowance, running, used, request)`,
  `charge(used, res, minutes, standby, ours)`,
  `chip_in_allowed(may_access, own, given, more)`, `kept`, `pool`.
- `commonty_compute_core::egress`: `verdict(ip, port, mining_listed)` and
  `nft(table, uid)`, the firewall for the hosting service's user.
- `commonty_compute_box::order::Order` and `order::verify`: what the
  controller may ask of a box's computers, as signed `compute-v1`
  envelopes for `compute/box/<box id>`.
- `commonty_network::vm`, where a VM joins a private network: the compute
  service connects to the box's attach socket and calls
  `request(attach, net, node)` (`net` the network's id, `node` its
  `name.owner`), getting the VM's `Settings` (MAC, `v4` /16 when it has
  one, `v6` /48, DNS servers, the `internal` domain, MTU 1280) and QEMU's
  end of the link as a file descriptor, passed to QEMU as
  `-netdev stream,id=pnN,addr.type=fd,addr.str=<fd>` (a number) or, over
  QMP after `getfd`, as `netdev_add` of type `socket` with `fd` the name
  (`stream` cannot look a getfd name up), with
  `-device virtio-net-pci,netdev=pnN,mac=<mac>`; the guest's cloud-init
  network config sets the addresses statically, on-link (no gateway), and
  routes `~internal` to the DNS servers. A node the records do not place on
  this box is refused; one NIC per network the thing is on (a game server
  is on its owner's network and its players').
- `commonty_control_worker::network::Places` (the engine's `net`), where
  the controller's placer says where a hosted thing runs on the private
  networks: `place(owner, name, kind, box_key, now)` (kind `computer`,
  `site`, `database` or `game-server`; `box_key` the box's key at the
  controller) when it starts or moves, `remove(owner, name, now)` when it
  stops for good. The box hears at once (`net-v2`).
- The controller's game servers (`core/control/worker`, games.rs), each a
  device-signed client request, paced and checked against the names log as
  the computers' are:
  - `game-create`: `{"id": 16 hex, "name": a label, "game": the catalogue
    id, "cpuMillis", "memory", "disk": bytes (whole GiB, from 9; a quarter,
    8 to 32 GiB, the system's), "where": "any" | "myHardwareOnly",
    "sshKeys": the creating device's}`, answered with the server as
    `games` lists it.
  - `game-change`: `{"id", "do": "start" | "stop" | "restart" | "delete" |
    "restore" | "purge" | "resize"}`, a resize with `"cpuMillis",
    "memory", "disk"`; answered with the server.
  - `game-chip-in`: `{"server": "game:<owner hex>:<name>", "cpuMillis",
    "memory", "invites": {"body", "by", "sig"}}`, the amount the asker
    gives it from now (0 and 0 takes it all back). Giving more needs the
    server's invite list as `commonty_network::kept::sign_invites` made it
    (a device of its owner, naming the asker as invited or managing);
    taking back needs nothing but having given. Anyone else, and anyone
    not invited, is answered `no such game server`, as for one that is not
    there. Answered `{"server", "name", "running",
    "stopped", "mine", "chipped"}`: the total only.
  - `games`: `{"games": [{"id", "name", "game", "cpuMillis", "memory",
    "disk", "rootBytes", "homeBytes", "where", "running", "trashed", "box",
    "boxKey", "ours", "unmade", "purging", "failed", "pending", "address":
    "<name>.<member>.internal", "thing", "chipIns": [{"account",
    "cpuMillis", "memory"}], "chipped"}], "chippedIn": [{"server", "name",
    "owner", "running", "mine", "chipped"}], "room": {"any", "mine"},
    "elsewhere": {"running", "most", "free"}}`.
  Computers' requests never list or change a game server, nor Games' a
  computer. The box's order for one is a computer's, with OS `games`, the
  login `owner` and two networks.
- The users Worker's `POST /v1/guests` and `/v1/guests/read`
  (`commonty_accounts_worker::guestbook`; the client's `Users::guest_step`
  and `guests_ledger`, both signed by a device): guest invites to a game
  server, by `game_thing(owner, name)`.
- `commonty_network::kept::sign_invites(device, &Invites)`: a game server's
  invite list, offered on the feed by the owner's device.
- `commonty_compute_box::now` and `now.sock` (`{"node":"name.owner"}`,
  one line each way), and `commonty_storage_net::compute_now::ALPN`: what
  a computer is doing now, for its owner's devices.
- The game channel (`qemu::Dirs::game`, `qemu::GAME_PORT`): a game
  server's QEMU gets `-chardev socket,id=game,path=<vm dir>/game.sock,server=on,wait=off`
  and `-device virtserialport,chardev=game,name=commonty.game.0`; in the
  guest the runner serves `/dev/virtio-ports/commonty.game.0` with the
  JSON lines of its control socket (`commonty_games_runner::control::Request`),
  one request a line, its answer a line carrying the request's `id`. The box
  is the only client, through a pipe running as the computer's user, one
  request at a time per server, each with a deadline (30 s, 180 s for stop,
  save, rollback and backups) and its answer at most 8 MiB. The box sends
  `{"do":"spec","spec":<commonty_games_core::spec::Spec>}`; `status`
  answers `spec` (false until one came), `status`, `want_running` and
  `asleep`; `backups`, `backup-read {save, offset}` and `backup-write
  {offset, bytes_b64, end}` move a backup as a zip archive 4 MiB at a time;
  `rollback {save}` keeps the world as it is, puts the save back and starts
  the game again.
- `wake.sock` beside now.sock (the same group): `{"node":"name.owner"}`
  starts the game server carrying that node if, and only if, it is asleep
  on this box, never one its owner stopped; asks while a wake is under way
  are the same wake. Answers `{"ok":{"waking":true}}` at once (the start
  runs on) or `{"error":...}`. `commonty-compute-box wake CONFIG` asks it.
- `game.sock` beside now.sock (the same group): one line each way,
  `{"node":"name.owner","req":<runner request>}`, passed to that server's
  runner (any request but `spec`; `status` of a server whose VM is off is
  the box's: `vm`, `asleep`, `want_running`; a running one's says `vm` and,
  without settings, `waiting: "no settings yet"`; either names the `game`,
  the catalogue's id, `custom` or null before settings, so a player's app
  shows its cover and how to join), or
  `{"node":"name.owner","box":<verb>}` with `{"do":"configure","settings":<commonty_games_core::spec::Settings>}`
  (checked, kept; answers what `settings` does), `{"do":"settings"}` (the
  form's values, the server's credentials apart in `secrets` for its owner
  only, update on start, auto-stop and the backup interval),
  `{"do":"backups"}`, `{"do":"backup-get","save":N,"offset":O}` and
  `{"do":"backup-put","offset":O,"bytes_b64":...,"end":B}`. An asleep
  server's backups are the copy the box took out, read at offsets that are
  whole pieces. Per server one ask under way and one waiting, the rest
  refused; 8 under way on the box, a place there taken only by the ask
  that holds its server's channel, so one server's asks never take more
  than one; a line at most 8 MiB. Who may ask what is the caller's to decide
  (commonty-games-core's access); the socket is its group's only.
- `commonty_network::Router::set_wake(Wake)`: called with `name.owner` of
  a local node with no port when a packet for it arrives (throttled per
  node), on the packet's path, so it must not block.
- `commonty_storage_net::game::ALPN` (`commonty/game/1`): a stream with one
  ask, the `game.sock` line itself (`{"node":...,"req":...}` or
  `{"node":...,"box":...}`); the answer one line, `{"ok":...}` or
  `{"error":...}`. Who may ask what: `game::needs` and
  `commonty_network::records::game_place`.
- The app's image picker (`imagePicker(list, value, onchange)` in
  `app/web/screens/computers/computers.js`): a list of `{id, name, base}`,
  the chosen `id` as the element's `value`; the window's `computers` list
  answers `images` in that form, and `create` takes `image`.
- `commonty_compute_box::computer::Computer`: the saved settings
  (`check`, `resize`, `needs`); `qemu::Installed` (`make_root(computer,
  image, dirs)`,
  `make_home`, `grow`, `launch(computer, dirs)` (each of `computer.networks` a waiting
  port), `qemu::nic`, `unit`, `memory_max`) and `qemu::Dirs`, and
  `qemu::save_now`. A game server is a `Computer` whose image is the
  game's.

## How it behaves

- How a computer is reached, what runs beside its VM and what the box
  trusts are architecture choices and go to David. There is no vsock:
  vhost-device-vsock drops a guest's packets over 32 KiB and stalls when
  both ends send at once.
- QEMU's `stream` netdev cannot use a getfd name, so the NIC is a `socket`
  netdev. Bytes to and from the guest and ssh are passed with plain reads
  and writes: `io::copy` splices between a socket and a pipe and leaves
  answers unread.
- A computer runs on a box with 12 GiB of memory or more.
- A stale order is judged from what the box holds now, so after an agent
  restart an older order of a computer changed since can show as failed
  until the next order succeeds. Only orders handed on and not yet told are
  sent again, and they wait a day at most.
- The controller paces every asker (pace.rs): 12 client requests a minute,
  past it a 429 with Retry-After, and a box hinted at most once a minute. A
  paced hint is a row in the object's `hints` table, written before the
  alarm that sends it is set and deleted once sent, so a restart loses
  none. A box takes a hint at most once a minute and backs off after a
  failed ask, as the app does with the Computers list.
- A computer left running is started again after its box boots, beside the
  orders, waiting 5 s doubling to a minute, 30 tries: the storage service's
  attach socket may come up after the compute service.
- `commonty computer ssh <name>` runs the system's ssh with a one-off
  ssh-agent socket the command serves, each signature asked of the app over
  the developer agent (the key never leaves it), and a ProxyCommand,
  `commonty computer connect <name>`, through the app's own network stack
  when the device is not joined through the system. The app signs
  `publickey-hostbound-v00@openssh.com` logins too. Nothing listens on
  loopback: the agent connection itself (this user's socket, uid checked)
  is carried to port 22. A first login asks twice in the window.

## The private network, as built

(`core/network`, `tests/network`, `proofs/model/Network`)

- Box side: the storage box
  service keeps the records (`network-records.json` beside its key, the
  hub's `Carry`), takes `commonty_network::ALPN` on its transport and hands
  those connections to the router (`link::serve_all`), and trusts a key
  when `BoxTrust` or the router's `NetTrust` does (`boxside::Either`); a key
  only `NetTrust` lets in is marked (`NET_ONLY`) and refused on every
  other protocol (storage, the feed, converting). The
  router's networks follow the keeper at once (`boxside::follow_records`).
  Its own records: the users log from where the keeper's ends (every
  `users_every`, at least 30 s), and every account chain its disks hold,
  each again as it is stored (`Carry::stored`). Placements reach it on the
  feed's local socket (a datagram that starts with `{`) or from another box.
  Settings: `control_key` (fleet.json `controlKey`), `network_attach`
  (default `/run/commonty-network/attach.sock`), `network_attach_group`
  (the compute service's group, `commonty.storage.networkAttachGroup`).
- Signers:
  - The controller (`core/control/worker`, network.rs) keeps each hosted
    thing's box and a count (`seq`, never below a thousand a second of the
    clock, so a lost update never gives one out twice); a move or a removal
    takes the next count, a removal is a tombstone said for two days. A box
    asks `net-placements` (twice a day, and at once on the `net-v2` hint
    sent when its things change), naming its storage node key
    (`commonty_network::NODE_FILE`, written by the storage box), and is
    answered its own things' placements and every tombstone, signed afresh
    to last 36 hours; nothing is written per ask (cost.rs
    `ROWS_PER_NET_ASK = 0`, measured in `controller_rows_written_a_day`). A
    box that names another's node key only misroutes the things placed on
    itself. Things on a box out of placement become tombstones.
  - The keeper takes the same count said again when it lasts longer (a
    renewal), and devices are sent the tombstones of their own accounts'
    and organisations' things, so a removal reaches them at once.
  - The control agent hands the answer to the feed socket, one record a
    datagram (`core/control/agent`, feed.rs).
  - The users Worker orders guests' steps (`/v1/guests`, guestbook.rs:
    invite, accept, revoke, cancel, leave, each signed by a device of the
    account over `step_bytes`) with commonty-accounts-guests' rules and
    signs the ledger whole with the names key after each change (`version`
    only up), tidied when read. Guests' names and grants never go out
    unasked: only a member's device reads it, signed
    (`POST /v1/guests/read`, `read_bytes`). A step's answer is the new
    signed ledger, which the device offers its box over the feed, so a
    revoke reaches the networks at once; members' devices read and offer it
    every six hours as a safety net (`READ_EVERY`). A
    grant counts on a server's network only where its inviter is a member
    who may invite there by the node's own records (the owner, a manager
    the invite list names, or the owning organisation's Manage rung).
  - A game server's thing names its owner (`game:<owner hex>:<name>`,
    commonty-accounts-guests' `game_thing`); a placement whose thing is
    another's is nothing.
  - A game server's invite list (`kept::Invites`: managers and invited
    members, a version) is signed by a device of its owner, or of an
    account with Manage over the owning organisation, checked against the
    chains and access records the node holds; it travels as a record
    (`Rec::Invites`) from the owner's device over the feed. It is taken only
    for a server the controller has placed now (else it waits, `Early`),
    each owner's servers hold at most 64 lists, so one member's flood keeps
    nobody else's out, and a list goes with its server's placement; its
    version stays as a high-water mark (on disk too), so an old list is
    stale when the server is placed again.
  - Limits: one record is at most 48 KiB, so the guests ledger signed whole
    holds about 150 grants before it needs pages.
- The attach socket (`vm::serve_attach`) is what the compute service calls
  (Interfaces for other services); its file belongs to the compute
  service's group only.
- App side (app/device/src/privnet.rs):
  the app keeps a `kept::Keeper` (signers from fleet.json, file
  `network-records.json` beside its state), takes every `Event::Records`
  its `Follower` gets (feed.rs) and offers its box what it reads itself
  after each sync: its users log pages, the access records it checked
  (`Users::access_held`), the guests ledger (read signed every six hours,
  and any step's answer) and the invite lists it signs (Settings' `network`
  command, `invites`). A router runs on its transport (net.rs: ALPN
  `commonty_network::ALPN` only, trust the box roster or the router's
  `NetTrust`, `router::Either`) and follows the keeper
  (`follow_records`, now on every platform). Each network the device is on
  is joined in the app by default (`userspace::Stack`, forwards from
  127.0.0.1 to `.internal` names, kept in `network.json`); through the
  system once the person allows it in Settings, Network: on Linux the app
  runs itself as `network-helper create` under pkexec (polkit asks), which
  makes `cmty<id>` for the asking user (PKEXEC_UID) with only the network's
  own addresses (`tun::create_for`, `.internal` routed with resolvectl),
  then opens it unprivileged; on Android one VpnService interface carries
  every network (Vpn.kt, `tun::run_many`) after the system's consent.
  Windows and macOS join in the app only.
- On a VM: IPv4 only where the network's /16 does not clash on the node
  (100.64/10 has 64 of them); IPv6 always.

Open in VS Code (not built): VS Code's Remote-SSH needs an ssh-agent socket
that outlives a command. Either the ProxyCommand also serves one for its
connection's life (a fixed path per computer in the user's runtime folder,
each signature still asked in the window), or a long-lived agent from the
app. Until that is chosen, the page has no VS Code button.

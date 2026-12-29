# Static sites

Status: the parts that need no box, Worker or screen are built (Built and not
yet). What a site is, where it runs and its addresses are decided in
[compute.md](compute.md); this page is how the static ones work.

## From a push to a page

1. **Set up.** The device reads the repository's top folder and finds the
   framework, package manager, commands and output folder (`detect.rs`).
   A site in a folder is found too: the folders in the top one and the
   packages in `apps`, `packages` and `sites` are looked in, and the member can
   name any other. It is built there.
   Nothing of the repository is run. A repository that needs a server is told
   what would make it static. The member can change every field. Setting it up
   commits `.commonty/workflows/site.yml` to the default branch, whose build is
   the first deployment; one that is there already is left as it is. The Site
   tab of a repository and `commonty site` do the same through one function
   (`core/git/remote/src/siteapp.rs`), and every change a program asks for is
   asked in the app first.
2. **The build** is an ordinary CI workflow in the repository, `site.yml`
   (`build.rs`): same VM, firewall, queue and approval of strangers' pull
   requests as any job ([ci.md](ci.md)). It has no secret and publishes
   nothing: it leaves an artifact.
3. **Packing** (`pack.rs`), on the member's device, when a passed run's
   results are read: each file is checked, compressed ahead when that helps,
   and all of them are put in one object (`bundle.rs`). What the way in does
   not carry is refused (The way in). Hidden files are left out. What came of
   it is the last line of the run's log; a site that cannot be deployed fails
   no run, and what was live stays. The Site tab shows each deployment's log
   (its last 256 KB), and says when the last build failed or was not deployed.
4. **The deployment** is a signed list of every file by its hash, the commit
   and the site's rules. It is named by its own hash and never changes. It is
   kept beside the repository, encrypted for a private one
   (`core/git/remote/src/sites.rs`).
5. **Live** is a second, small signed record: which deployment the address
   shows, the last 10, and open previews. It is worked out from the builds
   there are and from what a person chose, so two devices that each deploy
   lose nothing of each other's. Boxes take the deployment first and this
   record after, so a switch is one step and a rollback sends no file.

An open page follows all of it by itself: queued, building, live, or why not.
The newest push is built again when asked for, on the page or with
`commonty site build <repo>`: after a build that failed, or when it reads
something that changed. Not beside one that is going on.
The window is told when a run begins, fails and ends, and when a box takes it.
The log of a build going on can be opened under it and follows it
([ci.md](ci.md), Following a job).
The address on the page can be copied, and opened once something is live; the
app makes the address it opens, never the page.

A push whose build cannot start, because an action is out of reach or the
workflow does not read, is kept on the device with the reason
(`build_unbuilt`, `siteapp.rs`). The Site tab shows it, and the device starts it
by itself: after a minute, then ever more seldom, down to four times a day. A
newer push, or a deployment of the same commit, ends it.

Rules that follow:

- Builds end in any order; the newest push stays live.
- After a rollback pushes are built and wait, until someone puts one live.
- A deployment can be forgotten, for one that published something by mistake.
- A page opened before a switch still finds its scripts, if their names carry
  their hash, while its deployment is kept.
- A pull request from a fork is built once approved, but gets no preview: a
  stranger's page would stand at a member's address.
- A pull request of the member's own shows its preview beside its checks: of
  which revision, its address once previews are open, or why there is none.
  Visitors to the public Git site do not see this part yet.
- A preview is only for members until its site's previews are opened. Till then
  it is not in the live record and no box is given it, since anyone could then
  fetch it: the app opens it on the member's device (Previews only for
  members).

- A site is built only on the owner's own boxes, also when its repository is
  public and its other jobs go to any box: another's box could change the files
  before the device signs them, and nothing would show it. The page says so when
  a site is set up. What a job on any other box leaves for the site is refused,
  and the end of its log says why.

## A site with a server

Off, and not whole: a server is found, built, packed and signed, and a box
starts it for a visitor where `commonty.sites.servers.enable` is set, which no
box has. The app sets one up where the fleet's `sites` say `servers: true`, which
it does not; without it such a repository is refused with what would make it
static.

- **Found** (`served`, `detect.rs`), never by running anything: Next.js, Nuxt,
  Astro and SvelteKit with their Node adapters, and any other repository whose
  `package.json` has a `start` script and none of the frameworks that make only
  files. Next.js is built in its standalone form by a variable, so the
  repository needs no change. A Dockerfile, which wins (compute.md), is not
  read yet.
- **Set up** (`either`, `detect.rs`; `siteapp.rs`) with the start command shown,
  for the member to change, then or later from the next build on. A server is
  proposed only where files are not enough: a build script without a start
  command that is known stays files until the member writes one. Empty is files
  alone. A Next.js package of a workspace takes the whole workspace with it,
  since its standalone folder is laid out otherwise there. A `site.yml` that is
  there already and builds the other kind is not overwritten: the page says to
  delete it.
- **Built** by the same workflow, which leaves two artifacts: the files, as for
  any site, and `commonty-site-server`, one `server.tar.gz` of all the server
  needs. For Next.js and Nuxt that is the folder they make for it; for the rest
  the repository as the build left it, packages and all. At most 256 MB packed.
- **Packed** as it is. The device does not open the archive: only the server's
  own VM ever does. A build that leaves a server for a site set up as files, or
  none for one set up with a server, is not deployed, and says so.
- **Signed** in the deployment beside the files, with how it is started. The
  command is the member's, from the site's own record, never the build's.
- **Answered:** redirects first, then a file, then the server, which also gets
  every request that is not a GET or HEAD. Until a box runs one the answer is
  503 and is kept nowhere.
- The server listens on `PORT`, and learns the visitor's address, host and
  protocol from the usual `x-forwarded-` headers. The box writes those itself
  and drops what the visitor says of them.
- **Passed on** (`core/sites/box/src/forward.rs`): one connection a request, the answer sent on as it comes. A preview
  and what is live never share a server. A server answers 128 requests at once
  on a box, all sites' together 1,024; it has 60 seconds to begin, and is sent
  100 MB at most. What it sends counts in the visitor's and the site's share as
  files do. WebSockets are not passed on.
- **Held back of its answers** (`pass.rs`): a cookie's `Domain`, so that it is
  for this address alone, and `clear-site-data`, both of which reach the sites
  beside it; `alt-svc`; and its word to the edge, which keeps nothing of a
  server's but what says it is `public` and sets no cookie, and that for 20
  seconds.

All five were asked through the box's own code too. An Astro site refuses its
own forms unless its config names its address (`security.allowedDomains`),
since only then does it believe the forwarded headers; setting one up has to
say so. The others need nothing.

- **Awake only when asked** (`core/sites/box/src/awake.rs`): the first request starts a deployment's server and waits for
  it, one start however many ask. After 10 minutes with no request and none open
  it is stopped. As many run at once as may all take their most within the
  servers' share of the box's memory: 2 on a box with 8 GB, 5 with 16, 10 with 32,
  never more than 16, and none with 2. Past that share the kernel would end one,
  whoever's it is. At most 4 are one site's, its previews with them, and one fewer
  than the box runs where that is less, so that another site has room:
  where all are taken the one unused longest makes room, a site's own first, and
  with none unused the visitor waits. One that fails to start, or broke, is not
  started again for 10 seconds. A deployment that is shown no more has a minute
  to finish its answers.

- **Reached** (`core/sites/box/src/channel.rs`) over the VM's own vsock, whose host side is a Unix socket (decided by
  David 2026-12-28): the box opens no port. Each deployment's VM has a folder of
  its own for it. The VM's user makes the socket there and lets the sites
  program's group connect once the server answers; nobody else can look inside,
  the users of other servers neither. The box only ever connects: the hypervisor hands a guest that connects outwards to a file beside
  the socket, none is ever made, and the sites program could not make one. What
  is in the folder is taken for a stranger's, so a link there is not followed. A
  VM has 5 seconds to accept a connection; one lasts 15 minutes at most, and
  carries 100 MB in and 1 GB out.

- **Started** (`core/sites/box/src/vm.rs`) by a program of its own for each
  server, `commonty-site-server`. The sites program, which strangers talk to, starts no VM: it asks on a local
  socket and hands over the archive. The starter needs no root, and the VM lasts
  as long as that connection, so nothing runs on when either program is gone.
  The VM has the guest's system and its archive, both read-only, and no network
  at all yet: it answers, and reaches nothing. The archive's space on the box is
  free again once the VM has it open. A server has 60 seconds to answer; one
  that does not is stopped, and why is said to the sites program.

- **Its archive** (`core/sites/box/src/asked.rs`) is read out of the box's store
  a chunk at a time, each held against what the member signed before it is
  passed on. One that is not that starts nothing. Every 5 seconds the box looks
  which servers no address shows any more: those of an earlier deployment, a
  preview that is closed, a suspended site.

- **On a box** (`os/services/sites/servers.nix`, off): systemd starts that
  program when the sites program, and nobody else, connects to a free place's
  socket. There are 32 places, for at most 16 servers and those that are ending, and
  each runs as a user of its own, made while it runs, without a
  capability, a network or a device but `/dev/kvm`. A server has one processor
  and 512 MB; the program that holds its VM is stopped past 256 MB more. All
  together get a quarter of the box's memory at most, and none is started where
  less than 1 GB beside its own would stay free. Of the box's `/run` it sees its
  VMs' folder alone. What
  one leaves behind, also one that was killed, goes with its unit; and before
  each start root clears every folder whose user runs nothing any more, so that
  nobody who broke out of a VM can keep another site's server from starting.

- **Inside** (`core/sites/image.nix`, `guest/`): one system for all servers,
  never written and started anew each time, with Node 24 as the workflow has. A
  visitor waits for it, so the box starts the kernel itself, without firmware,
  and nothing runs but three scripts' worth of steps: five modules, the archive,
  the server, and the VM's vsock port passed on to it. It takes as many bytes of
  its disk as were packed, unpacks them as an ordinary user, and starts the
  command as that user, who can become no other, cannot read the disk and sees
  no process but its own. What the server writes is in the VM's memory and gone
  with it. The VM takes no connection before the server listens, which is how
  the box knows that it is up, and ends when the server does. What the server
  prints is kept nowhere yet.
- **How large**: 131 MB, most of it Node and its libraries, compressed.

Tried on small apps of all five kinds: the workflow's own steps, the archive
unpacked elsewhere, the server started from it alone. First answers came within
half a second, and every script a page named was among the files.

A box that knows servers but runs none answers for such a site's files and 503
for the rest, and doors send visitors there all the same: servers are to be
switched on for all boxes that hold sites at once.

A box that does not know servers takes no deployment that has one, and an older
app does not read such a site's record: neither may be set up before both are
out.

## Previews only for members

**Open** beside a deployment on the Site tab shows it in the member's own
browser: a pull request's preview, or an earlier version before going back to
it. No box, tunnel or domain has a part in it (`core/sites/src/preview.rs`).

- The app fetches and decrypts the deployment as it does the repository, and
  serves it on this device's loopback addresses alone. Its files have no name
  on the disk while it is open.
- The address is `name--member.<128 random bits>.localhost` on a random port,
  new each time. Another account of the computer, or a page in the same
  browser, can reach the port but gets 404 without that name. Each address is
  a site of its own to the browser, so it shares no cookie with another.
- It is not cached, and tells the sites it links to nothing. A site's own
  `Access-Control` headers are left out.
- It closes when the app locks, or an hour after it was last asked for.
- Chrome, Edge and Firefox take every `.localhost` name to be this computer.
  A browser that asks the system instead may not find it.
- Only the owner's devices open one so far: a person a repository is shared
  with cannot.

## Who answers

Decided 2026-12-24 (David): members' boxes answer, not Cloudflare's hosting.

- **Several boxes** in different homes hold each live site: at least two, as
  for anything always on (compute.md). They are placed as other copies are
  ([addresses.md](addresses.md), Copies across homes): the member's device
  works out the choice and signs it, and the controller does not learn it. A
  box that stops is left out and another is given the site; visitors are not
  to notice. A member with one home and My hardware only has one home's uptime,
  and is told so.
- **My hardware only holds for visitors too.** Only the member's own boxes
  hold such a site, answer for it, or pass its traffic on: a box that only
  passes it on can read and change it as well (The way in).
- To a member's device, whoever answers is one small interface (`host.rs`):
  give a deployment, show what is live. Boxes are one of its kinds.

## The way in

Decided 2026-12-24 (David): Cloudflare Tunnel. It costs nothing, needs no
open port, and shows no home's address to visitors.

- **One wildcard name.** The box finds the site by its host name, so
  a new site needs no DNS record and no rule. Cloudflare's limits, read
  2026-12-24: [1,000 tunnels an account, 25 connected boxes a tunnel, 1 MB of
  rules a tunnel](https://developers.cloudflare.com/cloudflare-one/account-limits/);
  [a wildcard may be proxied](https://developers.cloudflare.com/dns/manage-dns-records/reference/wildcard-dns-records/)
  on every plan; a newer free zone has
  [200 DNS records](https://developers.cloudflare.com/dns/manage-dns-records/).
  It states no limit on a tunnel's traffic.
- **The doors.** Cloudflare sends a visitor to the nearest of the at most 25
  boxes connected to the tunnel, whichever site they ask for. A door that does
  not hold the site passes the request to a box that does. addresses.md has
  every healthy box as a door: 25 is the most that can be.
- **What that means for My hardware only.** One tunnel for all sites cannot
  keep that promise, since any door may get any request. Such a site needs its
  own DNS record, which goes before the wildcard, to a tunnel only its
  member's boxes are on. That is one record per site, so at most some 200 in
  a newer zone. **Open: David's to decide.** Until then such a site gets no
  public address.
- **TLS ends at Cloudflare**, which holds the certificate's key: it can read
  and change everything a visitor gets. So can the door.
- **One account for all.** The account, the domain and the tunnel are shared by
  every site, so one bad site can get all of them limited or blocked. Reports,
  takedown and limits on new members come before any site goes live.
- **What it may carry.** Cloudflare's
  [terms](https://www.cloudflare.com/service-specific-terms-application-services/)
  let it limit an account that serves "video or a disproportionate percentage
  of pictures, audio files, or other large files" without a paid service for
  them. It gives no number. Ours (`way.rs`): no video, 25 MiB a file, 200 MiB
  of pictures, audio and downloads a site. A deploy over them is refused with
  the file's name, the limit and what to do instead.
- **A member with larger files** keeps them with a video or file service of
  their own and links to them. A bucket's public address is no way round: it
  comes in by a tunnel too. Members sending files to each other are not
  affected: that does not pass Cloudflare's CDN.
- What the rest knows of the way in is one value (`way.rs`), and a box is only
  asked over HTTP, so another way in changes neither records nor serving.

### The tunnel's key

`core/control/worker/src/doors.rs`, `core/control/agent/src/doors.rs`. Off
unless the controller's settings name `sites_under`; none does, and nothing was
tried at Cloudflare.

- The controller makes the tunnel and the wildcard name, picks the doors and
  gives each the key. A box can be one when its signed release says that its
  front door knows the sites' domain (`sites:door`). Every owner's first box
  goes before anyone's second, so no member fills the 25 places.
- **All doors have the same key**, so a box taken out of the fleet keeps a
  working one. Then the controller makes the next tunnel, the doors connect to
  it beside the first, the name goes over once half of them are on it, and a
  minute later the first is deleted. No visitor waits. With honest doors
  answering, the box is off in two to three minutes; otherwise after ten.
- What is noted is who was ever given a key, before it is given. A box that is
  retired, removed or whose owner is banned changes the key; one that is
  silent, paused or gave its place to another does not. One change ends before
  the next begins, so boxes that come and go cannot hold one up.
- A door that restarts connects again with the keys it has, without the
  controller. The controller's silence takes no door away.
- The sites' domain cannot be Commonty's own, nor above or below it: the
  controller then makes no tunnel. The one exception is the next section.

### Under commonty.org for now

David decided on 2026-12-26 that until sites have a domain of their own, his
stand under `commonty.org` (`blog--david.commonty.org`), and nobody else has
any. One object says so, `sites` in `fleet/fleet.json`: the app, the boxes and
the controller read the same one. Its `ownerOnly` is what lets the domain be
Commonty's own; without it everything refuses that domain as before.

- **Whose:** the account the names log has as the fleet's owner, by its key and
  not its username. A box shows only that account's sites, and only those placed
  on the owner's own boxes; another member's correctly signed site gets 404 and
  no door. The controller takes names and domains from no one else. The app
  offers a site to nobody else.
- **Names:** only `name--member` goes to the sites program. `git.commonty.org`,
  `git-<box>.commonty.org` and every other name go where they went. A name that
  could pass as Commonty's (`login--david`) is refused by the app, the box and
  the controller (`name_ok`, compute.md).
- **Records:** one in DNS for each site and open preview, no wildcard
  (`core/control/worker/src/names.rs`), so the tunnel's key answers for no name
  but the sites'. The owner's device says which sites are up; the controller
  makes and removes the records, at most 100. It never changes or deletes a
  record it did not make: it leaves the name alone and says why. The old
  `*.commonty.org` can stay.
- **Doors:** only the boxes pinned as the fleet's and those `doors` lists by key.
  No other box is ever given the tunnel's key. If `ownerOnly` is lost while the
  domain is still Commonty's, no box is given one at all.
- **Whose a box is** the box never says itself: one that lies would say it is the
  owner's. `boxes` lists the owner's by storage key. The app places a site on
  those alone and takes it off any other an earlier placement names, and the
  front doors send visitors to no other, whatever a placement says. With none
  listed no site is placed. A member's "My hardware only" elsewhere goes by the
  boxes their own devices added to the account.
- **The tunnel's program** (cloudflared) hands visitors on to where Cloudflare
  says, so a fault there could point it at anything on the box or in the home.
  It has an account of its own that reaches port 7498, the names it asks for at
  1.1.1.1 and Cloudflare's tunnel servers (198.41.128.0/17, port 7844), and
  nothing else (`os/services/control/fence.nix`). A joined box's own tunnel has
  the same fence, with its ports 7490 and 7495.
- **The cookie stays open:** a script on a site can set a cookie for all of
  `commonty.org`, and the browser then sends it to Commonty's pages. `commonty.org`
  cannot go on the Public Suffix List. So only what the owner publishes themself
  stands there, and what their build takes in is their risk. Commonty's pages
  must not trust a cookie for that; none is to be added.
- **Old passkeys:** a page under `commonty.org` may ask for keys made for that
  name before they moved to `id.commonty.org` (accounts.md). Nothing in the log
  says which name a key was made for, only when it was added. What it takes, in
  the accounts part: Settings shows "made for the old address" at each passkey
  and security key added before the app's first release with `id.commonty.org`
  and not made again since, with one button that makes it again
  (`app/device/src/account.rs`, `remake`); once the owner's list has none,
  `LEGACY_RP_ID` and its branch in `through_key` go. Until then the risk is a page
  the owner published asking the owner to touch such a key.

**Moving to a domain of their own** is one change of that object: the new `domain`
and `zone`, and no `ownerOnly`. The controller then makes a wildcard there, the
boxes serve the new names, and a device brings each site up under its new address
at its next look. The old records stay until this is added at Cloudflare, by
hand: a redirect rule that sends `*--david.commonty.org` to the same name and path
under the new domain (301). Cloudflare answers it, so no box needs a name under
`commonty.org` again.

### A member's own domain

Through [Cloudflare for SaaS](https://developers.cloudflare.com/cloudflare-for-platforms/cloudflare-for-saas/plans/),
read 2026-12-24:

- 100 names are included for the whole of Commonty, then $0.10 each a month.
  We stop at 100 (compute.md). Turning it on asks for a way to pay, also on
  the free plan: David's step.
- The member adds one CNAME at their DNS. Cloudflare checks it and gets the
  certificate. No wildcard names. A bare `example.com` works only where their
  DNS flattens a CNAME; else `www` and a redirect.
- The names come to one fallback address of ours, a proxied record to the
  tunnel. The visitor's host name is the member's, which the wildcard rule does
  not match, so the tunnel has one rule for any name. Read, not tried.

The member types `www.example.com` or `example.com` on the Site tab, which shows the
DNS records to add and then, by itself, that the domain works.

- **Whose a domain is.** Cloudflare only checks that a name leads to us. A name
  still pointing here after its site was taken down could then be added by
  anyone. So the first record is ours: a TXT at `_commonty.example.com` with a
  hash of the account and the domain. Nothing is asked of Cloudflare before it
  is seen, and it is looked at for as long as the domain is served. One found
  by way of an alias does not count: a wildcard alias would let whoever has its
  other end prove it.
- **A wish holds nothing.** Anyone may type any domain. Only the record gives it
  to them, so nobody keeps an owner from their own.
- **`www` and the bare name** are one domain, of one member, for one site. The
  one typed is the site's; the other leads to it, or shows the site itself while
  the first does not work. A bare name takes no CNAME in plain DNS: it needs an
  ALIAS (also called ANAME, or CNAME flattening). Where there is none, `www`
  works alone. A name inside a domain, such as `blog.example.com`, has no `www`:
  the controller sees by its NS records which kind it is.
- **The certificate** is Cloudflare's to get and renew, by its own check over
  HTTP, which needs nothing of the member while the name leads here. When it is
  stuck for an hour, or a renewal for a day, the controller asks again.
- **When a domain goes.** Taken away by its member, or by one who is a member no
  more: its names are deleted at Cloudflare at the next step, within seconds, and
  their certificates with them. Its record gone, by DNS that did answer: after a
  day, or at once when another member's record stands there instead. DNS or
  Cloudflare not answering takes nothing away.
- **To another member** it goes only by a record just seen, and only after
  Cloudflare has let the first one's names go.
- **The hundred.** 3 a member, 100 names in all (`customDomains`, fleet.json).
  [A name counts from the moment it is added](https://developers.cloudflare.com/cloudflare-for-platforms/cloudflare-for-saas/quotas-and-billing/),
  also while it waits, so one that does not work after three days is deleted,
  and added again once its record is there. At 100 the member is told that no
  more are free.
- **The controller** (`core/control/worker/src/domains.rs`) keeps all this as
  one list and one next step, as for the tunnel. It looks every half minute
  while the member is at it, every six hours once all is well. A member's device
  asks it (`site-domain-add`, `site-domain-remove`, `site-domains`). It is off
  unless the deployment's `sites_under` has `own`.
- **What a box needs.** A word signed by the controller: name, member, site,
  number, and where the name leads (`core/sites/names`). A box serves a name only
  with one, and by the one with the highest number, so no member can name
  another's domain. It has no end date, or a member who is away for a month would
  lose their site: a domain taken back gets no more visitors, because its names
  are deleted at Cloudflare.
- **The names lead** to `domains.` under the sites' domain, which is Cloudflare's
  fallback address and goes over to a new tunnel with the sites' own name.

- **On a box** the member's device puts the words beside the site
  (`sites/<label>/names/`), on every box, since any may be a visitor's door. The
  box's program reads them all and writes the names into the front door's file.
- **The sites' tunnel has a front door of its own** (port 7498), for any name may
  be made to lead there. It shows members' sites, by address or by a domain there
  is a word on, and 404 for the rest: never what the box serves for Commonty,
  which the other front door (7495) gives any name.
- **The site's first address** goes on working and names the domain as canonical,
  so search engines keep one of the two.

- **The member's device** (`app/git/src/domains.rs`) asks the controller when the
  Site tab is open, twice a minute at most while a record is awaited, and once
  each half hour with its look at the sites. It gives every box the words, and
  takes from a box one the controller no longer gives. When the controller does
  not answer, nothing changes and only the domain's card says so.
- **A site taken down** gives its domains back by the record that says it was
  taken down. A site a device cannot read keeps them.
- **`commonty site domain`** shows and does the same. Each change is asked in the
  app first, and a program let into one repository changes no other's domain.

**Not tried:** anything at Cloudflare. Its names, statuses and calls are as its
published API client has them (7.5.0, read 2026-12-25). Its
[reference design](https://developers.cloudflare.com/reference-architecture/design-guides/extending-cloudflares-benefits-to-saas-providers-end-customers/)
has a tunnel behind the fallback address; ours is to be tried.

- **Previews** stay under the sites' domain: a script in a pull request must not
  run where the member's visitors are signed in.
- **Suspended** is by site, so it holds for its domains as well.
- **My hardware only** gets no own domain on the shared tunnel, for the reason
  above (The way in).

| Threat | Met by |
| --- | --- |
| A domain left pointing here is taken by another member | the TXT of the account, seen again before it changes hands |
| A member names another's domain | the controller's word, for one member and one site |
| An old word is shown again after a domain changed hands | the highest number on a box |
| One member uses up the 100 | 3 a member, and names that do not work deleted after three days |
| A member asks for a domain first, to keep its owner out | a wish without the record holds nothing |
| A preview reads what a domain's visitors have stored | previews stay under the sites' domain |

**David's:** turning Cloudflare for SaaS on.

## On a box

`core/sites/box`, `core/storage/net/src/front.rs`, `os/services/sites`,
`app/git/src/sites.rs`. Off unless a box's facts name the sites' domain; none
does.

- **Placing** is that of any always-on service of a member (addresses.md): two
  copies, homes first, signed by the device, agreed to by each box, paid with
  allowance on a box that is not the member's. A site asks for 50 millicores
  and 32 MiB. The device places it again when a box that holds it does not
  answer: after a deploy, and with a sync at most every half hour.
- **The files** go into the member's own space on those boxes, in the clear, as
  a public repository's do, and count there as the member's. Every box gets the
  signed placement, for any may be a door. The files go first, so no door sends
  a visitor to a box that has none.
- **The program** looks at the spaces every 5 seconds. It holds no key and
  keeps only how often each site was opened: after a restart it reads the rest
  again. It serves a label
  only for the account whose username is in it, what one of that account's
  devices signed, at most 100 sites and 64 MiB of file lists a member.
- The store keeps this program a queue of its own, with one worker
  (`commonty.storage.publicAccounts`), so a member's own reads and writes neither
  wait nor fail for a site's visitors. It reads for four visitors at once;
  the others wait their turn.
- Of one member's names it asks at most 16,384 a look, and passes over what no
  site of theirs has. What is served goes on being served past that.
- **The front door** asks its own program when this box agreed to hold the site
  and is still named, else the boxes that do, over the transport. One that is
  not reached in 2 seconds, or does not begin its answer in 8, is passed over
  for the next and asked last for a minute. A site on My hardware only is
  passed on to no other box, and taken from none.
- Each request ends its connection between tunnel and door, for the tunnel
  sends requests for different sites down one connection.

## A box is not trusted

A browser cannot check our signature, so:

- Only boxes the member allows hold their site: their own, or any (compute.md).
- **Checks at random.** The member's devices, and other boxes, fetch pages of
  the live site through its public address as a visitor would, and compare them
  with the signed deployment. Built for the member's devices: each half hour
  the front page and one other file of every live site, by chance
  (`core/sites/src/checks.rs`). What is wrong stands on the Site tab for a
  month. The sites' zone must have every Cloudflare feature that rewrites pages
  off, or right answers look wrong.
- **Other boxes look too**, for the days no device of the member is on: each
  box, about every half hour, at every site it holds, as a visitor. It has the
  signed deployment, but not the member's key, and it may lie itself, so it
  takes nobody out. Its word (site, file, time; `core/storage/net/src/doubts.rs`)
  is signed by its storage and reaches the member's devices with the reach
  book, for a week. A device then asks for that file 12 times, and judges only
  by what it gets. It does so for one file of a site each six hours and reads
  32 MB at most, so a box's false word costs little.
- **Who it was.** The door puts two headers before the box's own: a name for
  the box that answered and one for itself (`answerer`, front.rs). A name is a
  hash of the box's key and the site: the member's device knows it, a visitor
  learns only that it is the same box, and not across sites.
- **Out at once.** After a wrong answer the device asks for the same file 12
  times more. When another box answers rightly, the one that did not is taken
  out: the member's signed site record names it, the site is placed on others,
  and their doors ask it no more. The door is taken out too when it passed on
  nothing right. When nobody answers rightly, the pages are changed on the way
  there (or by every box): the owner is told and nobody is taken out, for that
  would only take the site down. Not reaching a box is not a wrong answer.
- The owner reads it on the Site tab and can let the boxes back in there, or
  with `commonty site let-back`.
- Off the tunnel only an admin can take a box, by taking it out of the fleet
  (The tunnel's key): until then it still answers the visitors Cloudflare sends
  straight to it.

What stays possible: while no device of the member is on, a box that lies is
seen but goes on answering. A box that lies only to some visitors, or for a short
time, can go unseen. A door and a box see who visits and what they ask for. A
check through Cloudflare cannot tell whether Cloudflare, the door or the box
changed an answer. A door can lie in the names it gives as well, and have
another box taken out in its place: the owner sees that a box was, and can let
it back.

## Serving

- `/about` is `about`, `about.html` or, sent on to it, `about/`. An app that
  routes in the page gets its page for unknown paths, never for a missing
  script. `404.html` is used when there.
- Pages are asked for again each time (`max-age=0`, ETag from the bytes) and
  files named by their hash are kept for good, by the browser: the edge asks
  again after 20 seconds whatever a site says, by the hash, so that a site suspended or taken
  down is gone there too. So nothing is purged at a deploy; Cloudflare's free plan allows 5 purges by host a minute for the
  whole account.
- Text is compressed ahead with gzip, once, at the deploy, and sent so when the
  other side reads it. Cloudflare makes other kinds from it for the visitor.
- `_redirects` and `_headers` in the built folder write a site's rules, in the
  form other hosts read: `/old/* /new/:splat 301`, and a path with `Name:
  value` lines set in under it. They are not served. A line that cannot be used
  stops the deployment and is named. Nothing is passed on to another server
  (`200` with an outside address).
- Redirects and headers are the member's, checked when signed and again by the
  box.
- A site is not sandboxed as a bucket's page is (buckets.md): it needs its own
  storage and modules. What keeps sites apart is that each has its own
  address, and that nobody's cookie reaches it.
- A box that can reach nobody goes on serving what it has.
- In ten seconds one visitor (one home's IPv6 network counts as one) may ask a
  site 500 times and be sent 128 MB, and a site may be asked 10,000 times and
  send 1 GB on one box (`limits.rs`). What counts is what the box reads: a byte
  of a chunk counts as the chunk. Past that the answer is 429, "try again".
  Counted in memory and written nowhere.

## Suspended

An admin suspends a member's site by its label, or one file wherever it is by
the hash of a chunk of it: `commonty-storage public suspend <name--member>
--key <admin.pub>`; `lift` undoes it and `suspended` lists what is. The whole
list is one record signed with an admin's SSH key (`fleet.json`, `adminKeys`),
put on every box beside the fleet's public files and replaced only by a newer
one.

- It is gone everywhere within the minute. Every box that can be told is told at
  once; a box looks every 5 seconds, apart from its looks at members' spaces,
  and answers 451 for what is on the list; the edge asks again after 20 seconds
  (Serving). It touches nothing of the member's: lifted, the site is back.
- A box passes on within 3 seconds a list it did not have before. One that could
  not be told asks one of the others every 30 seconds, in turn, and seconds after
  it starts. So a box that is back from being away has the list
  within 35 seconds; until then it may serve a suspended site.
- What a visitor's own browser has kept stays with them: pages are asked for
  again each time, files named by their hash are not.
- A list that is lost or does not open lifts nothing while the box runs. A box
  that starts and finds one it cannot open serves no site until it can; one that
  finds none counts as a box that was away.
- The owner reads it on the Site tab within half an hour, while a device of
  theirs is on.
- A box's owner can ignore the list, as they can change any page (A box is not
  trusted). What stops that is not sending visitors to the box.

## Visits

The Site tab says how often the site's pages were opened today, in 7 days and
in 30. Each box counts what it served, and a member's device adds the boxes up;
one that does not answer is said to be missing.

- **Counted** is a page that a browser opened: the request says it navigates
  (`Sec-Fetch-Mode`), and it is no preview and not fetched ahead. Programs, and
  the looks devices take at sites, are not. Kept are numbers by site and day
  for 30 days, never who.
- **Who reads them:** the box's storage gives a member's device that member's
  own (`core/storage/net/src/site_visits.rs`), and nobody another's.
- **A box may lie** about them. Nothing is decided by them.

## All sites

Settings, Admin lists every member's site that is up: whose it is, the boxes
that serve it, pages opened in the last 30 days, and the live version's size.
What is suspended stays on the list, so that it can be lifted.

- **Each box says what is on it** (`core/storage/net/src/site_list.rs`). Its
  program for sites writes the list; its storage gives it only to a device of
  an admin by the checked names log. A box that is away is counted, not
  waited for.
- **Pages opened** are counted as under Visits.
- **A box may lie** about its sites and their visits. The list decides nothing.
- **Suspend at the row** changes the list under Suspended, signed with an
  admin's SSH key: one in `~/.ssh` or in the ssh agent of that computer. On a
  phone, or without such a key, the list can only be read.

## Speed

Measured 2026-12-24: a page of 750 KB (30 KB of HTML, a style sheet, a 300 KB
script, six pictures) from a box behind a home line of 20 Mbit/s up, 30 ms there
and back to the edge; the visitor 20 ms from the edge. TLS 1.3 and HTTP/2, new
connections, the middle of 21 tries.

| Visitor | First byte | Whole page |
| --- | --- | --- |
| New, everything from the box | 101 ms | 378 ms |
| The same without files compressed ahead | 101 ms | 544 ms |
| New, hashed files kept by the edge | 101 ms | 216 ms |
| Comes back, page unchanged | 100 ms | 100 ms |

Of the first byte some 50 ms is the visitor's own connection to the edge and 30
ms the way to the box and back. The edge was nginx on the same machine, the line
a program that delays packets: Cloudflare's own time, `cloudflared`, and the
hop from a door to another box are not in it. `tests/sites/speed.nix` is the
same as a VM test; its first run on a machine with KVM is still to come.

- The edge matters most for the whole page, so hashed names do. HTTP/2 and 3
  to the visitor are Cloudflare's; the box speaks HTTP/1.1 to the tunnel.
- **The nearest healthy box**: Cloudflare picks the nearest door. A door that
  does not hold the site asks the box that answers it quickest, and another
  when one does not answer. Not built yet.

## Threats

| Threat | Met by | Test (`core/sites/tests/contract.rs`) |
| --- | --- | --- |
| A repository's commands or names change the build job's rights | strings only, `${{ }}` refused, no secret in the job | `a_command_or_branch_cannot_become_another_part_of_the_workflow`; `core/ci/workflow/tests/site.rs` |
| A build leaves links, odd paths, or the repository's `.env` | files taken from the archive one by one, plain names, hidden ones left out | `only_plain_files_a_site_may_have_are_published` |
| Someone else's record, an old one, or another site's | signed for one site and one kind of record, numbers only go up | `an_older_record_a_strangers_or_another_sites_is_never_served` |
| A build says how its server is started, or a visitor is sent the server's archive | the command is in the member's own record; the archive is in no list a path is looked up in | `a_file_is_answered_first_and_a_server_not_running_is_said_to`, `sites_in_storage` |
| A server sets a cookie for the sites beside it, clears theirs, or has a page made for one visitor kept at the edge | taken out of its answers | `a_server_cannot_reach_the_sites_beside_it_or_stay_at_the_edge` (`core/sites/box/tests/servers.rs`) |
| A visitor tells the server they are someone else, or at another address | the box writes who asks | `a_file_is_the_boxs_and_the_rest_the_servers_who_is_told_who_asks_by_the_box` (`servers.rs`) |
| A server that hangs, or never ends its answers, takes the box from the other sites | a time to begin, and so many at once for each site | `a_server_that_hangs_breaks_or_is_sent_too_much_is_answered_for`, `an_answer_is_sent_as_it_comes_and_a_full_site_leaves_the_others_theirs` (`servers.rs`) |
| A switch seen half done | the deployment is held before the record is taken | `a_switch_is_whole_and_a_rollback_needs_nothing_sent_again` |
| A member takes another's address, or breaks another's site | a label is served only for the account its username is, from that account's space | `a_member_neither_takes_nor_breaks_anothers_site` (`core/sites/box/tests/homes.rs`) |
| A box answers for a site it was not given, or no longer | only with a placement it agreed to that still names it | `my_hardware_only_is_never_passed_on_and_a_box_answers_only_for_what_it_took` |
| A withdrawn site comes back | the number of the withdrawal is kept | `a_withdrawn_site_is_gone_and_its_old_records_do_not_bring_it_back` |
| A site's headers set a cookie for the sites beside it | refused when signed and when taken | `a_repository_sets_no_cookie_and_ends_no_header` |
| A site's redirects used to send people elsewhere | targets are what the member wrote; a visitor's path cannot name a host | `a_redirect_leads_only_where_the_member_wrote` |
| Phishing | reserved names (compute.md), an admin's signed list of suspended sites and files (Suspended) | `a_suspended_site_is_gone_from_every_box_within_the_minute`, `an_admin_suspends_a_site_and_a_box_that_starts_again_still_knows` (`core/sites/box/tests/homes.rs`) |
| Someone else suspends a site, or an old list lifts a suspension | an admin's SSH signature, versions only go up, a list that does not open lifts nothing | `what_is_suspended_is_an_admins_word_and_never_goes_back_to_an_older_one` (`core/storage/net/src/public.rs`) |
| Another box asks for one site and names a second, one on My hardware only | the request's own name must be the site it asked for, read one way only, one request a stream | `a_box_that_asks_for_one_site_gets_no_other` (`homes.rs`) |
| A connection the tunnel began for another service answers for a site | on a box with sites every request ends its connection | `a_connection_ends_after_a_request_whatever_it_asks_to_change_to` (`core/storage/net/src/front.rs`) |
| A fault in the program strangers talk to changes or deletes members' files | the box's store lets its account read and nothing else, by the account the kernel names | `an_account_that_may_only_read_changes_nothing` (`core/storage/store/tests/protection_off.rs`), `tests/sites/whole.py` |
| A member's own records keep the box busy: rubbish, thousands of tiny chunks | a share of each look, what was no good is left for a minute, no more chunks than a size needs | `a_member_s_rubbish_is_read_only_so_far_and_not_again` (`homes.rs`), `a_file_in_needless_many_chunks_is_no_deployment` |
| A member's thousands of names under `sites/` keep the box's store busy | so many a look, and what is no site's is passed over | `a_member_s_junk_names_are_listed_only_so_far` (`homes.rs`) |
| A box that builds the site changes its files before they are signed | built only on the owner's own boxes, and refused from any other | `a_public_linux_job_goes_to_any_box_and_the_rest_home` (`app/git/src/ci.rs`), `sites_in_storage` |
| A site's visitors take the box's store from its member | the sites program has a queue of its own there | `a_members_writes_beside_64_visitors_never_fail` (`core/storage/store/src/retention_rpc.rs`), `sixty_four_visitors_take_turns_at_the_store` (`homes.rs`) |
| One byte of a large file asked for again and again | the whole chunk counts | `over_http_a_byte_of_a_large_chunk_counts_as_the_chunk` |
| A site's header clears the cookies of the sites beside it, or keeps a file at the edge for good | refused, and the edge is told 20 seconds at most | `a_repository_sets_no_cookie_and_ends_no_header`, `the_edge_asks_again_within_seconds_whatever_a_site_says` |
| Bytes altered in storage | each chunk against its hash before it is sent | `over_http_an_altered_file_is_cut_off_and_never_sent` |
| A script on one site sets a cookie for the whole domain | **not met**: only the domain being on the Public Suffix List stops it. Under commonty.org only the owner has sites | |
| A member's box says it is the owner's, to be sent visitors | the owner's boxes are listed in the fleet's file, for the app and for the doors | `no_visitor_is_sent_to_a_box_that_only_says_it_is_the_owners` (`homes.rs`), `a_site_of_the_owners_alone_is_on_no_other_box` (`app/git/src/sites.rs`) |
| `ownerOnly` lost from the file under Commonty's own domain | no box is given the tunnel's key | `a_domain_the_check_refuses_gives_nobody_a_key` (`core/control/worker/tests/doors.rs`) |
| Somebody at Cloudflare's end points the tunnel at the box's other services or the home | the program's account reaches the way in for sites and Cloudflare alone | `sites-config`; `tests/lib/egress.sh` tries the rules without a VM |
| Another member's site, or a name of Commonty's, is answered for under commonty.org | the owner's key, and names with `--` alone | `while_only_the_owner_has_sites_a_box_shows_nobody_elses`, `under_commontys_own_domain_its_other_names_stay_as_they_are`, `a_name_that_could_pass_as_commontys_is_not_shown` (`homes.rs`), `only_the_fleets_owner_asks_for_names_under_commontys_own_domain` (`core/control/worker/tests/fleet.rs`) |
| The controller overwrites or deletes a DNS record that is not its own | it looks first, and touches only a name leading to a tunnel it made | `a_site_takes_no_name_that_has_a_record_and_leaves_it_when_it_goes`, `a_record_somebody_else_made_is_never_touched` (`core/control/worker/tests/tunnel.rs`) |
| A job before the build ran on somebody else's box and slips files in | the deployment is refused, with the job named | `a_job_after_one_on_somebody_elses_box_knows_it` (`core/git/remote/src/runs.rs`), `sites_in_storage` |
| Somebody the repository is shared with puts something live | only pushes signed by the owner's devices count in a repository of a person's (`Loaded::load`), so theirs go live when the owner merges them. Before that changes, theirs must wait for the owner's tap | |
| Idle visitors use up the handles the box's storage needs | 512 at a time, the rest wait in the system's queue; 10 s to ask, 120 s without a byte | `idle_visitors_leave_the_box_its_handles` (`homes.rs`), `tests/sites/whole.py` with 20,000 |
| A fault in the sites program reads other members' stored files, or reaches the box's network | **partly**: files are sealed on the device unless public, and it holds no key; of the network its account reaches the users service over https and answers the front door, nothing else of the box, the home or IPv6. It may read the store | `sites-whole`; `tests/lib/egress.sh` tries the rules without a VM |
| A hostile box or door serves something else | **not stopped, found by chance**: the member's devices check at random, take the box out of the site and say so (A box is not trusted) | `a_box_that_changes_a_site_is_named_and_taken_out` (`core/sites/box/tests/homes.rs`), `sites_in_storage` (`core/git/box/tests/releases.rs`) |
| Another account of the computer, or a web page, reads a preview open on it | the address has 128 random bits, and any other name gets 404 | `a_preview_answers_only_who_has_its_address_and_closes_when_the_app_locks` |
| A device taken off the account deploys | a box takes only the keys the account has now | `any_device_of_the_member_deploys_and_a_lost_one_no_longer` |
| A box taken out of the fleet goes on answering with the tunnel's key | the key changes, with no visitor waiting | `a_box_taken_out_is_off_the_tunnel_within_minutes_and_no_visitor_waits` (`core/control/worker/tests/doors.rs`) |
| One member's boxes take every place on the tunnel, or hold up a change of its key | each owner's first box first; one change ends before the next | `doors_are_at_most_what_a_tunnel_takes_and_one_owner_does_not_fill_them`, `a_change_ends_though_boxes_come_and_go_or_do_not_answer` (same file) |
| Two devices deploy at once, or a run is read twice | live is worked out from all builds; one run is one deployment | `sites_in_storage` (`core/git/box/tests/releases.rs`) |

The cookie is why nobody but the owner has a site under `commonty.org`.

## Built again without a push

For a site that fetches what it shows. The Site tab and `commonty site again`
say how often: each hour, day or week. That is a `schedule` line in `site.yml`,
written by a commit between two marks, at a minute that differs from site to
site. A member can write lines of their own instead; the tab then leaves them.

- It runs as every schedule does (git.md, Programs): while a device of the
  member is on, once for all that was missed, and on the default branch only.
  A site built from another branch is told so.
- **A build that changes nothing is not kept**, or an hourly one would push out
  within a day all that can be gone back to.
- After a rollback these builds wait as pushes do.

## Switching it on

Off now: `sites` in `fleet/fleet.json` is null and no box's facts name `sites`. One
box release is enough: it carries the code and the setting. In this order:

1. The three hosting groups in main; `sites-whole`, `sites-speed`, `sites-back`,
   `sites-old-controller` and `site-ci-vm` green on the commit of step 5.
2. **David** makes a Cloudflare API token with two rights and no more: Account,
   Cloudflare Tunnel, Edit, for the account the joined boxes' tunnels are in;
   Zone, DNS, Edit, for the zone `commonty.org` alone. It serves the joined boxes'
   tunnels too, whose names are in that zone (`box-<20 hex>.commonty.org`).
3. **David** gives it to the controller and nowhere else:
   `npx wrangler secret put TUNNEL_TOKEN --name commonty-controller`
   It takes the place of the one there. **He does not revoke the old one**: the
   Workers, the controller among them, are deployed with it. Without it none could
   be updated or put back.
4. **David**, for the zone at Cloudflare: off is everything that rewrites a page on
   its way (below), and he looks where the old `*.commonty.org` record leads.
5. One commit: `sites` in `fleet/fleet.json`,
   `{ "domain": "commonty.org", "zone": "<the zone's id>", "ownerOnly": true, "boxes": [...], "doors": [] }`,
   and `"sites": {}` in the facts of the owner's boxes that are to hold sites.
   `boxes` lists their storage keys (`commonty-mail-box key` prints a box's);
   `doors` the control keys of those that are not pinned in the fleet.
   `"servers": true` beside them only once those boxes have
   `commonty.sites.servers.enable`: the app then sets up sites with a server.
6. The box release and the app's release from that commit, on the owner's boxes
   and devices. The boxes' CI images are built anew (guest protocol 5).
7. The controller from that commit. The release train deploys it minutes after the
   commit is in main, so before the boxes have theirs, unless it is held. Either
   order will do: it makes no tunnel until a box says it can be a door, which a box
   does with step 6, and a box gets no key from a controller without the setting.
   **Whichever of 6 and 7 comes second switches sites on.**
8. The first site, by the guide (`docs/guide/apps/git/site.md`) with
   `docs/examples/site-page`, then `site-build`. Its record appears within a minute,
   and it is opened from a phone off the home's network.
9. One box off, then on: the page stays. The site taken down: its record is gone.

**Off again:** the sites taken down, so their records go; the tunnels deleted at
Cloudflare; then a controller without the setting. No box release is needed.

**What rewrites a page on its way.** A site is what was signed only if Cloudflare
leaves its bytes alone, and a box that is checked by its answers would look like
a liar (A box is not trusted). Off for the whole zone: Email Address Obfuscation,
Rocket Loader, Automatic HTTPS Rewrites, Mirage, Polish, Auto Minify, Server-side
Excludes, Hotlink Protection, Browser Insights (Web Analytics put in by itself),
Zaraz, JavaScript Detections of the bot settings, and any Snippet, Transform Rule
or Worker route that matches `*--*.commonty.org`. The names are from memory: some
may have moved, be gone or not be on the zone's plan. A page fetched by its
address and compared with the file in the repository says whether any is left on.

**The old `*.commonty.org` record** is from the system before this one (compute.md,
Addresses and domains), and where it leads stands nowhere in this repository. Not
proxied, it answers every name that has no record of its own, so a site taken
down leads there again. It is read at Cloudflare in DNS, Records before step 7,
and taken away unless something still needs it. The controller never touches it.

Off again: `sites` null, and a deploy and releases; the files stay, and the names'
records are taken away first, by taking each site down.

What only this shows, as no test here can: the real Cloudflare, a tunnel from a
real home, and a real box's CI. The DNS right covers all of the zone, mail's
records too, as Cloudflare has none for single names: the controller's own rule is
what keeps it to its own.

Before anyone else has a site: a domain of their own on the Public Suffix List,
an address for reports with someone who reads it, and an admin who has suspended
a test site once. Members' own domains need Cloudflare for SaaS, which asks for a
way to pay.

## Built and not yet

Built: everything under From a push to a page, On a box and Serving, and
Previews only for members. A passed run's files become a deployment and go to the
boxes where the repository has a site. The Site tab and `commonty site` set one
up, go back, open previews, choose My hardware only and take the site down. The
tab shows, and a site can be set up, only once `fleet/fleet.json` names
`sites`; it does not. A preview ends within half an hour of its pull
request closing, while a device of the member is on.

Tested: several boxes in one process, each with its store, program and front
door, joined by an in-memory transport (`core/sites/box/tests/homes.rs`); the
way from a push to taking a site down, on two boxes as VMs with sites switched
on there only (`tests/sites/whole.py`), where the workflow's steps run on the
laptop and not in a job; and the Site tab in the app's walk, with a domain the
walk sets. Not tried: a member's own box, the tunnel, and a site's build in
CI's VM.

Not yet: a server on a member's box (its code runs in the VM test alone), the tunnel
itself (its code is tested against a stand-in for Cloudflare, refusals included, and no controller is set to make it), the users Worker's order for withdrawals, reports and automatic
scanning. Members' own domains are built and tested against a made-up DNS and
Cloudflare, and no controller is set to take any. Each deployment keeps all
its files, also those the last one had, and a box's store keeps deleted ones as
long as it keeps any.

# Cloudflare

Status: designed (2026-12-05), not built. Today's pieces were made by hand or
by one-off commands.

Revised 2026-12-06 with the box lifecycle and privacy design in os.md and
accounts.md. Resource ownership, retries and permission boundaries below
must be implemented before replacing the existing deploy commands.

Everything Commonty has at Cloudflare is described in one declared file, and
one apply makes Cloudflare match it. Nothing is made by hand.

## The description

One file in the repository, `fleet/cloudflare.json`, listing:

- Workers: name, source folder, bindings, Durable Object classes and their
  migrations, compatibility date.
- Routes and custom domains.
- Secret names per Worker. Never their values.
- Tunnels and their routes: one per admin box, by name; one per joined box,
  by a rule the boxes Worker fills (Boxes).
- Access applications, for the admin boxes' SSH.
- DNS records.
- Email Routing rules.

## Apply

- One command, run by an admin, with a Cloudflare token kept outside the
  repository.
- It shows what it will change, then changes it. Run twice, the second does
  nothing.
- A missing secret is reported by name; the admin sets its value once, and
  apply never reads it back.
- Anything at Cloudflare that the description does not hold is listed, and
  removed only when the admin confirms. Distinguish resources managed by
  this file, those managed by the boxes Worker's registered rules and
  unrelated resources; absence from the static file is not authorization
  to delete a dynamically registered box's tunnel or DNS record.
- Track resource identities and dependency order. Existing Worker data,
  Durable Object identity and secrets survive ordinary updates; replacing
  a binding or migration must not silently create an empty service or
  destroy its old state. Import existing resources before reconciling them.
- Apply and box registration may race or stop after any API call. Persist
  operation state and retry idempotently: no duplicate tunnel, orphaned
  credential, recreated retired box or deletion of a live resource. Test
  failure and recovery between each dependent step.
- The unlock Worker changes rarely (os.md, Unlock): apply updates it only
  when its entry changed, and says so before.

## Boxes

- When a member's box joins (os.md, Other people's boxes), the boxes Worker
  adds its entry by the same rule apply uses: a tunnel named after the box,
  its route and DNS record.
- It holds a token that may edit tunnels and the boxes' DNS records only, not
  Workers, secrets or other records. This is the required authority boundary,
  not an assumption about Cloudflare's token granularity. Verify actual
  supported scopes; zone-wide DNS authority does not enforce record-only
  access. Isolate provisioning authority where the provider cannot enforce
  that boundary, and keep admin repair tunnels outside the joined-box
  provisioner's authority.
- The tunnel's credential is encrypted to the box's key and handed to the box
  with acknowledgement and retries. It keeps no plaintext credential;
  delivery may retain an encrypted envelope until acknowledged, and must
  recover safely if the first response or acknowledgement is lost. Specify
  rotation and revocation, including already-connected tunnel replicas.
- Removing or retiring a box deletes its tunnel and record the same way.
- A joined box's entry is never written to the repository: the rule is, and
  the boxes Worker's records fill it.
- These records contain no readable account-to-box directory. Registration
  and owner commands follow accounts.md's Ownership and moderation protocol.
- Departure stops new assignments and starts repair immediately; it never
  waits for an owner to remain connected. Revocation records outlive tunnel
  deletion so retries and stale workers cannot register the box again.

## Today's pieces, as entries

- Workers: users, mail, storage, alerts, unlock, assetlinks and crash, with
  their routes on commonty.org. crash (`workers/crash/deploy.sh`) has its
  Cloudflare logs off: it keeps no address (app.md, Crash reports).
- The site Worker (`commonty-site`, `workers/site`): commonty.org itself,
  static files served by Cloudflare on the route `commonty.org/*` (the apex a
  proxied AAAA 100::), its Worker answering only `/release.json` and the 404
  page. `workers/site/deploy.sh` builds it with the newest app release.
- home1's tunnel, its SSH address and its Access login, made by
  `commonty fleet tunnel add`.
- Email Routing to the mail Worker.
- `git.<domain>`: a custom domain of the control Worker, which sends its
  requests to the boxes running public Git, each through its own tunnel at
  `git-<box>.<domain>` (`commonty tunnel add`). The fleet-wide git tunnel and
  its shared token are retired.

The one-off commands and deploy scripts that made these go once apply
covers them.

The control Worker (commonty-controller, controller.commonty.org) and its per-fleet
SQLite Durable Object place services and public CI and keep the registry of
members' boxes. It reads the users Worker's public signed names log over a
one-way service binding; the users Worker has no binding to it. Its signing
seed is a Worker secret. See [control-plane-protocol.md](control-plane-protocol.md)
for authority, persistence, traffic budgets and outage behavior.
The old system's relay still answers at control.commonty.org
(`commonty-control`, used by node1) until node1 is retired.

## Not in it

- Members' verified email addresses: the users Worker adds those
  ([email.md](email.md)).
- What Workers store. Whatever it is, it is never a box's address, a hash of
  one a Worker could undo, which boxes share a home, or which boxes hold
  copies of the same thing ([addresses.md](addresses.md)); every Worker runs
  with Workers Logs and Logpush off.
- The Cloudflare account's own login.

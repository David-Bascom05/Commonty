# Cloudflare

Status: designed (2026-12-05), not built. Today's pieces were made by hand or
by one-off commands.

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
  removed only when the admin confirms.
- The unlock Worker changes rarely (os.md, Unlock): apply updates it only
  when its entry changed, and says so before.

## Boxes

- When a member's box joins (os.md, Other people's boxes), the boxes Worker
  adds its entry by the same rule apply uses: a tunnel named after the box,
  its route and DNS record.
- It holds a token that may edit tunnels and the boxes' DNS records only, not
  Workers, secrets or other records.
- The tunnel's credential is encrypted to the box's key and handed to the box
  once. The boxes Worker keeps no copy.
- Removing or retiring a box deletes its tunnel and record the same way.
- A joined box's entry is never written to the repository: the rule is, and
  the boxes Worker's records fill it.

## Today's pieces, as entries

- Workers: users, mail, storage, alerts, unlock and assetlinks, with their
  routes on commonty.org.
- home1's tunnel, its SSH address and its Access login, made by
  `commonty fleet tunnel add`.
- Email Routing to the mail Worker.
- The git site's tunnel, proposed in [git.md](git.md) (The way in): it shares
  one token across boxes, which per-box tunnels replace once load balancing
  is designed.

The one-off commands and deploy scripts that made these go once apply
covers them.

## Not in it

- Members' verified email addresses: the users Worker adds those
  ([email.md](email.md)).
- What Workers store.
- The Cloudflare account's own login.

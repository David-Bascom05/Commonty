# Passwords

Status: design started 2026-12-20 (David, in conversation). Nothing built.

A password manager for members: logins, cards, notes and passkeys, filled in
automatically in browsers and on phones, shared within a family or an
organisation.

## Decided

- Use the official Bitwarden apps and browser extensions (David, 2026-12-20).
  They are mature, audited and free, and give autofill on every platform. We
  build no password manager, extension or phone autofill of our own.
- Point them at a Bitwarden-compatible server run by Commonty, not
  bitwarden.com. Default: Vaultwarden. Before committing to it, explore how
  well it integrates with Commonty (David, 2026-12-20): see Exploration.

## Why it fits

- Bitwarden is end-to-end encrypted: a vault is locked on the member's devices
  with keys from their master password. The server holds only ciphertext, so a
  box running it cannot read anyone's passwords. That matches "no box is
  trusted".
- The official apps load no code from the server. Bitwarden's web vault does,
  so it is not served from boxes (a hostile box could serve a fake one).

## Exploration (to do before deciding)

How well Vaultwarden fits, point by point, with what it would take:

1. Sign-in: can members sign in with their Commonty account (Vaultwarden's
   SSO/OIDC support, with Commonty as the provider), and what stays separate
   (the master password still derives the vault key)?
2. Accounts: members and organisations created from Commonty's accounts and
   orgs (no separate sign-up), and removed when a member leaves or closes their
   account (including the 90-day closing rule).
3. Storage: where Vaultwarden's database and attachments live. Options:
   SQLite on one box with its files kept in Commonty storage, a box taking over
   when it dies; or a server that stores each vault in Commonty storage
   directly. What metadata the server sees in the clear.
4. Reaching it: the apps need one HTTPS address they can always reach,
   including phones away from home. Through Cloudflare's tunnel to a box, the
   front-door design (docs/design/addresses.md), without Cloudflare storing box
   addresses or learning which box runs it.
5. Failover: one box at a time runs it; another takes over within seconds,
   with no lost writes and no two writers.
6. Push: Bitwarden's apps sync live through Bitwarden's push relay. What that
   reveals and whether to use it, our own feed, or none.
7. Sharing: Bitwarden organisations and collections mapped to Commonty orgs and
   families.
8. Recovery: losing the master password loses the vault (Bitwarden's
   emergency access aside). How that sits with Commonty's recovery key.
9. Licence and updates: Vaultwarden's AGPL, and keeping it current with the
   Bitwarden apps.

## Threats

To be filled in with the design: a hostile box running the server, Cloudflare
watching traffic, a stolen device, a removed member keeping access, a box that
serves a stale vault.

## Open questions

To ask David one at a time, after the exploration.

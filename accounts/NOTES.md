# Accounts: decisions taken while building

## Names log (core/src/log.rs)

- Limits (security review, 2026-12-03): an account renames at most once per
  30 days of log time (`RENAME_GAP`) and holds at most 5 old names
  (`MAX_OLD_NAMES`), so at most 6 names; beyond that a rename is refused and no
  old name is ever freed (a freed name could be taken to impersonate). A member
  has at most 5 open invite requests (`MAX_OPEN_REQUESTS`); an admin declines
  them (`DeclineRequest`) and an invite answers them.
- Log time: entries carry `at`, stamped by the Worker when it takes the entry
  in (the signer cannot know it, so it is not signed; the hash chain covers
  it). It is untrusted but monotone: an entry earlier than the previous one is
  refused (`Stale`). A lying Worker can at most let one account's own signed
  renames come sooner; it still cannot rename anyone without their signature.

## Names log, other decisions

- An invite names the invitee's key: the app makes a key at install and shows it
  as a join code; a member's invite request names that key too. A stolen invite
  link is then useless to anyone else.
- An account is its key for now. Device keys and revocation come with sign-in;
  the seam is `Entry.signer`, which the core only compares with `Account.key`.
- The fleet owner's key claims a name without an invite (the first account), and
  counts as an admin even before it has one; its account is an admin.
- Replays: every key has a strictly increasing sequence number. A refused entry
  does not use up its number, so it can be sent again once allowed.
- Renaming back to one's own earlier name is allowed; it still counts as a
  rename (the current name joins the earlier ones).
- Reserved words (76, `username.rs`): roles and staff words people trust, the
  RFC 2142 mailboxes, the fleet's service and page names, and words a page could
  show as someone (`null`, `guest`). Each is a well-formed name, tested.
- Not built: removing an admin, clearing approved proposals (an approved key stays
  in `proposed`; approving again is `AlreadyAdmin`).

## Organisations (core/src/org.rs)

- Roles (David, 2026-12-03): only an owner makes someone an owner, demotes or
  removes an owner, or hands ownership over; admins add, promote, demote and
  remove members, guests and other admins and change settings; nobody raises
  their own role (`may_assign`, ranks owner 3 > admin 2 > member 1 > guest 0).
  The last owner cannot leave, be removed or lose the role; ownership otherwise
  moves only by `succeed`.
- Who may remove others still follows the preset's setting: family lets owners
  remove (admins may not), work lets owners and admins. Anyone may leave,
  guests included.
- Writes and reads are separate (David, 2026-12-03). A write is accepted when
  its signer's own key is on the writers list, i.e. its member's role writes
  (`accepts_write`); demoting to guest takes it off at once, with no shared key
  change. Read keys (`epoch`) move only when someone leaves or is removed;
  adding a member or changing a role does not move them.
- The epoch is a u64; at its end `act` refuses with `Exhausted`.
- Members carry `since`, the log time they got their current role; `act` takes
  the log time.

## Succession (core/src/org.rs, `succeed`)

- When no owner is active, ownership goes to the active admin who has been one
  longest, else the active member who has been one longest, ties to the one
  listed first; never a guest. With nobody, `NoSuccessor`: the organisation
  closes as an account does (keep-a-copy offers, not built). Refused while any
  owner is active.
- Active: a heartbeat within `ACTIVE_FOR` (365 days). The caller passes each
  member's last heartbeat (`seen`, from the names log; a closed account
  passes 0 after its 30 days). Inactive owners become members and keep their
  read keys; the new owner can remove a closed account's membership.
- Heartbeats: a new names-log action, signed by the account, at most one per
  `HEARTBEAT_GAP` (a day), so the log grows slowly. A claim counts as seen.
  `POST /v1/heartbeat` with no name or key.
## Storage limits (core/src/usage.rs)

- A limit is in stored bytes, spares included: max(granted, contributed). What
  fits as files is shown beside it (`capacity`: whole stripes, 4 TB at 2+1 is
  2.67 TB).
- A shared organisation charges each counting member ceil(add / n); the caller
  leaves guests out. If one member is full nothing is charged.

## Worker (worker/)

- Requests: `POST /v1/{claim,rename,invite,request-invite,propose-admin,
  approve-admin,decline-request,heartbeat}` with JSON `{action, signer, seq, name|key,
  signature}` (hex). `GET /v1/log?from=&limit=` (at most 500) returns records
  with their index, the Worker's time stamp and hash, and the head.
- Signed bytes: `commonty-accounts/v1\0`, the fleet owner's key (so a signature
  is good for one fleet only), signer, seq (u64 BE), action tag, then the name
  (length byte and bytes) or the key. Ed25519 `verify_strict`.
- Chain: SHA-256 over `commonty-accounts-log/v1\0`, the previous hash (zeros at
  the start), index, time stamp, signed bytes, signature. Clients check the
  chain, every signature and every rule (`service::check_log`).
- The object stores each record under `e:<index>` before taking it in, so a
  failed write changes nothing. On a cold start it replays the stored records
  through the core and the chain, without checking signatures again (CPU). A
  very long log will need a snapshot; not done.
- CPU: one signature check, one core check and one hash a request; a test holds
  it under 5 ms natively with 300 accounts.
- Bindings: `NAMES` (Durable Object class `Names`, SQLite-backed:
  `new_sqlite_classes`), `FLEET_OWNER` (hex key). Not deployed.
- wasm build (`worker.nix`): crate2nix builds natively only, so this one build
  runs cargo with the crates vendored from `Cargo.lock`, and nixpkgs'
  `worker-build` 0.8.3 with nixpkgs' wasm-bindgen 0.2.121, esbuild and wasm-opt
  (no downloads). `worker` is pinned to `=0.8.3` and `wasm-bindgen` to
  `=0.2.121` to match. Output: `index.js`, `index_bg.wasm` (about 520 KB).
- Tests run natively through crate2nix; the Cloudflare glue (`glue.rs`) only
  compiles for wasm32.

## Shapes for Aeneas

- Field borrows inside counting loops, `||` with two lookups and a literal of
  one repeated byte (`b"www"`) do not translate: small helper functions instead.
- The module is `username`, not `name`: a field called `name` of type
  `name::Name` clashed in the generated Lean.

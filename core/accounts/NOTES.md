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
- An account is a key in the names log: the key its invite named (from the
  invite's code) or, for the fleet owner, the owner's storage key. Who speaks
  for it is the sign-in rules' business (below): `Entry.signer` stays the
  account, the record carries `by`.
- The fleet owner's key claims a name without an invite (the first account), and
  counts as an admin even before it has one; its account is an admin.
- Replays: every key has a strictly increasing sequence number. A refused entry
  does not use up its number, so it can be sent again once allowed.
- Renaming back to one's own earlier name is allowed; it still counts as a
  rename (the current name joins the earlier ones).
- Reserved words (76, `username.rs`): roles and staff words people trust, the
  RFC 2142 mailboxes, the fleet's service and page names, and words a page could
  show as someone (`null`, `guest`). Each is a well-formed name, tested.
- Admins cancel open invites (`CancelInvite`), make an admin a member again
  (`Demote`, which also clears its proposal) and remove members (`Remove`);
  the owner is never made a member or removed (`IsOwner`); only the owner
  approves admins (2026-12-04). A removed account stays in `accounts`, so its
  names stay held and its key is never invited or claims again, and is
  listed in `removed`. `is_member` (an account, not removed) is the one
  membership check: a removed account renames, asks, heart-beats and is
  proposed no more, `speaker_ok` is false for it whoever signs, its sign-in
  steps are refused (`Removed`), and the Worker drops its ways
  (`signin::drop_ways`, so the keys stay taken), its mail key and its
  password file; the names table keeps its names with no device and no mail
  key, so mail to it stops; password logins and mail routing find members
  only (`member_named`). Storage stops serving it too (2026-12-05,
  storage.md, Removing a member): boxes replay the log themselves and take
  the removed accounts' roots, their storage owner keys
  (`removed::removed_roots`); the storage Worker
  takes `GET /v1/removed`, those roots signed with the names key under
  `commonty users removed v1\n` (503 without NAMES_SEED).
- A cancelled invite's address (`m:`) and its unsent invite email go with
  it. `POST /v1/invites` (signed by one of an admin's ways, `at` within 5
  minutes) lists the open invites: the key, the address, the log time sent.
- Not built: clearing approved proposals (an approved key stays in
  `proposed` until demoted; approving again is `AlreadyAdmin`).

## Signing in (core/src/signin.rs, hold.rs, guess.rs; 2026-12-04)

- Ways in: at sign-up the account registers its root (the storage owner key:
  the recovery key speaks with it) and its first way, a device, in one batch
  with the claim. From then on only the root and listed ways speak for it
  (`speaker_ok`): the invite's key, whose secret was in an email, speaks for
  nobody. A way is a device, a security key, a passkey or a password; the
  last three are key pairs made from what they give back (hmac-secret, PRF,
  OPAQUE's export key), so each also joins the storage account as a member
  and opens the files alone.
- An added key (and a root other than the account's key) co-signs its step
  (`proven`; `way_bytes`, `root_bytes`), and is never a key in use or waiting
  in the names log (the owner, invited, asked for, an account): nobody lists
  someone else's key or squats one (security review, 2026-12-04).
- A removed way never comes back and is never refused for room: growth is
  bounded on adding (`MAX_WAYS` listed, `MAX_KEYS` ever). A way does not
  remove itself.
- The reminder (accounts.md: one device and the recovery key at sign-up)
  stays while fewer than two ways besides the recovery key and a password.
- Holds (`hold.rs`): one name per invite, `HOLD_SECS` (30 minutes) from when
  placed, never extended (holding the same name again keeps the old end),
  dropped when the invite holds another name or claims. They live in the
  Worker only, never in the log; claims check them (`may_claim`).
- Password guesses (`guess.rs`): counted when a login starts (OPAQUE's answer
  alone lets a client test a password); 5 free, then locked an hour, doubling
  per guess up to a week; a finished login resets.

## The users Worker (worker/, 2026-12-04)

- Renamed from the names Worker: it answers at `users.commonty.org`
  (`worker/wrangler.toml`), Durable Object `USERS` (class `Users`, one object
  named "users"), bindings `FLEET_OWNER`, `ADMIN_KEYS` (fleet.json's
  adminKeys), `LINK_ORIGIN`, service `MAIL`, secrets `NAMES_SEED`, `USERS_SEED`.
- Records: names-log entries and sign-in steps share one hash chain. Signed
  bytes carry the record's account, who signed (`by`) and its sequence.
- First invite (David, 2026-12-04: no owner setup, no UI for it):
  `FLEET_OWNER` is the fleet's key, no one's account; every signature names
  it. The admin keys sign for it with an SSH signature (`ssh-keygen -Y sign
  -n commonty-users`), and only invites (`commonty account first-invite`):
  `wire::verify` refuses an SSH signature on anything else, any Ed25519
  signature by or for the fleet's key, and any record naming it (invitee,
  way, root), and clients check the same in `check_log`. The rules let the
  fleet's key invite only before the first account: a new first invite
  replaces the open one, and the first claim moves the names log's `owner`
  to the claimer (admin, approves admins) and clears every invite left. So
  "owner" only means whoever joined first; the admin key invites no one
  after that. A first invite carries no email (no inviter to name), and the
  Worker drops the hold of an invite no longer open.
- `POST /v1/batch`: several records at once or none (sign-up, an invite
  and its email). Private fields never enter the log: `email` (an invite's
  address, or a new account's at its claim), `code` (the invite's code, for
  its email), `password` (an OPAQUE upload, with the password way it
  belongs to). An existing account changes its address only on its own
  (`POST /v1/email`, signed by a way, with its own counter), and the old
  address is told.
- `POST /v1/hold`, signed by the invite's key.
- `PUT/GET/DELETE /v1/mailbox/<32 hex>`: a new device's join request and its
  answer, written once, gone after 15 minutes or when it has joined; at most
  1000 waiting, 16 KiB each.
- `POST /v1/password/{register,login,finish}`: OPAQUE (opaque-ke 4:
  Ristretto255, 3DH, Argon2id on the device). The server setup is made at the
  first password request and stored with that request whatever its outcome.
- Registering a password (security review, 2026-12-04) is signed by the
  account's root or one of its ways (`register_bytes`: the account, the
  signer, a sequence above the last, the request's SHA-256), and spends a
  guess like a login. Its OPRF runs under a fresh random credential id, never
  the login's: the id becomes the login's only when a signed add-way commits
  the upload made with it (`password_cid` in the batch), so registering can
  never be used to test passwords against the live key offline.
- Mail (`mailside.rs`, docs/internal/mail.md): the users Worker publishes the
  mail Worker's names table (every account's names, its devices' keys, its
  mail key; signed with NAMES_SEED) and asks it for notices (signed with
  USERS_SEED): `verify` for each new outside address, an invite once its
  address is confirmed, `device` for a new way in (to the address on file
  before the batch), `address-changed` to the old address. Each is kept in
  the outbox (`o:<n>`) until the mail Worker takes it, asked again every 10
  minutes while the address is not confirmed, dropped after 14 days. Cost:
  the invite's code passes through both Workers on its way into the invite
  email; a lying Worker could use it to claim a name through that invite (it
  can refuse the real invitee anyway, and the claim is in the log the admin
  checks).
- Storage keys: `e:` records, `h:` holds, `g:` guesses, `p:` password files,
  `m:` addresses, `n:` address counters, `j:` mailbox, `o:` outbox,
  `x:` mail keys, `s:opaque`, `s:events`, `s:dir`, `s:dirseq`. `handle` returns what to store; the object stores
  it before answering and drops its memory if storing fails.
- `POST /v1/tmdb` (2026-12-10, movies.md, Metadata): the secret
  `TMDB_TOKEN`, handed to one of a member's ways on a request it signs
  (`tmdb_bytes`, `at` within 5 minutes); 404 when the secret is not set.
  Never stored with the object.
- `local.rs`: the same logic behind plain HTTP on 127.0.0.1, for tests.
- Clients (`client/`, crate `commonty-accounts`) fetch the log from where they
  stopped and check it whole (`check_log`); the fleet's key comes from
  fleet.json (`usersOwner`, written by `commonty account first-invite`) or
  the admin, never from the Worker; https only, but for this machine.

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

## Worker (worker/, before sign-in; still true unless said above)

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

## Access records (core/src/access.rs, worker/src/orgs.rs; 2026-12-05)

- An organisation and a person each have one record, its id a hash of the
  fleet and whose it is (`orgs::record_id`): the Worker cannot serve a
  second one for them, and the first change must name that id.
- Only its people read a record: `POST /v1/access/read` (a page of at most
  500 changes from `from`), signed by one of their ways with the time, for
  someone the record reaches now. Anyone else, a removed person included,
  gets the same refusal whether the record exists or not. Boxes do not read
  records yet; a box key the record lists is the way in when they do.
  `POST /v1/access/mine` lists a person's records. Team names are plain to
  the record's people.
- Nobody comes into an organisation without their own yes (`invited.rs`).
  Whoever may make the change that takes a person in signs it as an
  invitation (`POST /v1/access/invite`, `say`: invite, withdraw, accept,
  decline); the person signs yes to that very change and that very
  invitation, by its inviter's signature (`to`), so an old yes is none to a
  new one; only then is the change taken (`NotAccepted`). Being in is
  having a role or reaching everything, so somebody given parts of it is not
  asked, and nobody who is in already is. `POST /v1/access/invited` lists a
  record's invitations, or one's own. Each is one row (`~i:<person>:<id>`)
  with a mark (`~j:<id>:<person>`), good for 30 days, at most 200 a record;
  `~k:<id>` says that somebody said yes, and `access/mine` says it with the
  record (`accepted`), so no device asks for it. The change is then made by
  the first device of someone who may (`access_take_in`), which checks both
  signatures and that nothing was taken from the person since: the service's
  word takes nobody in. A signature counts while its way speaks for them: with
  the person's gone they are asked again, with the inviter's gone there is no
  invitation. An invitation is made to the record as it stands (`Index`), and
  anything taken from the person (a role, a grant, a place in a team) ends it. `/v1/info` says `invitations`; the record's form is
  as it was. Tests: `nobody_comes_into_an_organisation_without_their_own_yes`,
  `a_device_takes_nobody_in_on_the_services_word`,
  `an_invitation_signed_by_a_device_since_removed_is_asked_again`,
  `nobody_comes_back_by_an_invitation_from_before_their_access_was_taken`.
- An organisation's key is a hash of the fleet, its founder, the founding's
  sequence number and its name (`wire::org_key`): no secret exists for it,
  and it cannot be aimed at a key in use. A held name is not founded over.
- Each change is signed with the names log's length and head its signer saw
  and the signer's own time, never after the Worker's. The Worker judges it
  at the log's end, at most 16 records past what the signer saw
  (`NAMES_BEHIND`), and every check after does the same with the position
  stored. Devices refuse changes dated more than five minutes past their
  own clock. Names records are never dated before the latest access change,
  so a clock going back moves nothing out of place. Time rules (the daily
  window for new key sets, succession) use the signed time.
  What stays: a lying Worker with a removed device's key can place that
  device's change up to 16 names records before its removal.
- The Worker keeps each record's folded state, never its changes: a
  snapshot (`~s:<id>`) is written with every change, beside a small index
  entry (`R:<id>`: whose, kind, last time) and a mark per person the record
  reaches (`~m:<account>:<id>`, for `access/mine`). A cold start loads only
  the index; a request naming a record has its snapshot read first
  (`Book::ensure`, `Reply::need`), at most `LOADED` (256) held at once, and
  `mine` lists the marks (`Reply::list`). Changes are kept under
  `~a:<id>:<index>` and read a page at a time. Everything under `~` sorts
  after what a cold start lists. A snapshot that does not read quarantines
  its record: its id stays taken (no one starts it again), it takes no
  change, and only whose it is reads it; never the names log or other
  records.
- Each stored change carries `attest`: the names key's signature over its
  place (`attest_bytes`: the fleet, the record, the index, its hash, the
  hash before). Devices given fleet.json's usersNamesKey (`set_names_key`)
  and boxes (`users_names_key`) take a change only with it; the box keeps
  what it kept at its indexes and fails closed on two signed changes at
  one (`Record::Fork`). Without NAMES_SEED the Worker signs nothing.
- A snapshot is one stored value (Durable Objects take at most 2 MB): a
  change other than a take-back is refused (`Full`) when the snapshot after
  it, with room for a key set per grant, would pass `SNAPSHOT_MAX`
  (1,900,000 bytes), so a take-back always fits.
- Devices keep each record as checked (`Checker`) and fetch and check only
  the changes after it, asking for the last kept one again so another
  history of the same length shows; `act` changes a record in place, never
  copying it (a refused grant's sets put back what it changed).
- Changes are refused only by rules and bounds that leave take-backs free:
  a day's changes per record (`DAY_CHANGES`) and a record's changes in all
  (`RECORD_CHANGES`, 200,000) count everything but take-backs, which need
  something before them to take back. New thing key sets from grants are
  bounded per account and per record per day (`MAX_MADE`, `MAX_MADE_ALL`);
  grants, teams and people have bounds far above honest use, for the
  Worker's time (a benchmark in core/tests/access.rs).
- The people a change names must be members of the fleet.

## Key sets (keys/, worker/src/mls.rs; 2026-12-05)

- A commit's tag names the log position it was posted at; the Worker takes
  a bundle only there (and no MLS epoch past one a commit per entry, and no
  place past its record or names log), so a device that sees one elsewhere
  knows the Worker moved it and waits: a reordered log forks no device. A
  Worker showing different bundles at one position to different devices
  can still split them into two groups: availability only, since every
  commit's membership is checked against the record.
- Keys are named (record epoch, generation): a new epoch starts generation
  0, a commit removing a leaf starts the next, so a revoked device or a
  removed account never derives the key new data is sealed under. `key`
  gives the newest, `key_at` one generation.
- A commit past the device's epoch, read with every entry before it, is
  junk and refused; the log reads on.
- A device too far behind (its entries left the window, a joiner whose
  Welcome did, a Welcome that did not check, or its own commit lost before
  it saved) says so (`POST /v1/mls/behind`) at every sync until a Welcome
  comes; the next holder to commit removes its leaf and adds it again (only
  when it can put it back), and the mark goes when a commit lands from an
  account that took one of its packages. A commit or Welcome whose keys
  message does not open or agree is refused whole; a joiner derives the key
  a commit started itself. Last-resort packages declare their extension in
  the leaf's capabilities, or nobody could add them. An entry evicted for room is read
  past; the device asks to be added again only when the next commit shows
  it missed a real one. When every holder has fallen behind, the first of
  them by way starts the group anew at the log's end and adds the others.

## Organisations integration review (2026-12-06)

- Sharing changes now use `signin::may_in`: taking access away uses Remove,
  other changes use Grant. The access-history checker applies the same
  names-log-visible pending-removal rules. Live access reads and discovery
  use Use, and the Worker also supplies current email holds. MLS posting
  and taking packages use Grant; publishing a way's own packages and asking
  to rejoin use Use. A held target's packages are not handed to another way.
  Email holds remain private Worker state; they are not independently
  reconstructible from the public names log.
- Public client access reads require the configured `usersNamesKey` before
  accepting any history. Missing anchors fail closed. Changing the anchor
  clears checked prefixes and requires all attestation signatures to check
  again; remembered heads still prevent accepting a fork. This does not
  define a names-key rotation protocol.
- The extracted account proofs are regenerated against the rebased core.
  The axiom audit includes access grant authority, team joining and closure.
  The existing permission-table proofs cover the core policy; service and
  client regression tests cover its HTTP routing and attestation wiring,
  which are outside the extracted core's proof boundary.
- Production organisation and MLS gates remain closed. End-to-end content
  ownership, storage sealing and cross-device access to actual organisation
  content remain unfinished, as listed in `docs/design/accounts.md`.

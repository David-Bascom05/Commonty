# Accounts

Status: the rules, the users Worker and signing in are built (`core/accounts/`,
`app/`), not deployed; items 1, 2, 3, 7 and 8 below are proved, in the model
and on the Rust, and so are the sign-in rules (holds, ways in, revokes,
password guesses). What is and is not yet is listed at the end.

This page covers who has an account, how they sign in, and what is kept
about them. Git (git.md) and storage (storage.md) build on it.

Design revision 2026-12-06: Bans and download access, and Ownership and
moderation below supersede the earlier removal/privacy behavior. They are
requirements to implement, not claims about the current code or proofs.

## Who joins

- Invites only, for now. Joining by bringing a qualifying box comes later.
- Admins invite. Members can ask for someone to be invited; an admin approves.
- Admins can propose that someone becomes an admin. Only the fleet's owner
  approves that.
- The fleet's owner is whoever joined first, nothing more: every account is
  made the same way and is an ordinary account. The first is an admin and
  approves admins.

## Bans and download access

Decided with David 2026-12-06; not implemented yet.

- A ban immediately blocks uploads, new content and running jobs. It does
  not block the member from downloading their existing files.
- Downloads remain available for 30 days from the accepted ban. The app
  communicates the deadline. Any current admin can extend it with a signed
  log operation; an extension changes only the deadline, never restores
  uploading, jobs or other ordinary membership powers.
- The deadline and extensions are ordered, checked account state, not a
  separate 30-day timer started on each box. After expiry the stored files
  are eligible for deletion. Extensions cannot recover data already erased;
  deletion requires sufficiently current authoritative state so a stale
  box cannot ignore an accepted extension (storage.md, Removing a member).
- Sign-in, key access, catalog discovery and relay access needed to download
  must still work. Keep the credentials needed for that restricted access;
  do not implement a ban by dropping every sign-in way. Recovery and device
  revocation must remain safe without granting content-write authority.
- Internal repair keeps the existing files available during the download
  period, including an extension. It is not an upload permission for the
  banned member. Service-specific reads must preserve existing access rules
  and cannot grant new access to another member's or organisation's data.
- All of the member's boxes are treated as leaving immediately: stop using
  them and start repair without waiting for their cooperation or the normal
  failure delay (os.md, Removing a box). The account's download period does
  not keep those boxes trusted.
- Admins can attribute abuse to the responsible account. A malicious job is
  attributed to its submitting account, not automatically to the person
  whose box happened to execute it. Evidence and administrative operations
  are authenticated, and replay cannot revive privileges or shorten an
  accepted extension.

## What an account has

- A username: the person picks it at sign-up and may change it. Lowercase
  letters, numbers and hyphens, 2 to 39 characters. A changed name stays
  reserved for its account and redirects, so links do not break and nobody can
  take it. Nobody can pose as the system:
  - Reserved words are refused outright: roles (`admin`, `support`, `staff`),
    the fleet's services and pages (`git`, `api`, `www`, `docs`, `login`), and
    every mailbox the system sends from or RFC 2142 names (`notices`, `alerts`,
    `storage`, `postmaster`, `mailer-daemon`, `billing`, `info`).
  - A name holding `commonty`, `admin`, `support`, `security` or `official`
    anywhere is refused, a digit standing for the letter it looks like (`0` o,
    `1` i or l, `3` e, `4` a, `5` s, `7` t): `commonty-support`, `admin2`,
    `c0mmonty`, `adm1n` and `5upport` are all refused. Innocent names that hold
    a stem, like `badminton` and `supportive`, are refused too, by choice.
  - The rule binds new claims, renames and holds. A name already in the log
    keeps the rule it was claimed under, so a word reserved later never stops
    the log from replaying; the log's first three records (the first claim)
    are the only ones under the older rule, and clients hold every later record
    to today's rule.
- A display name, and a profile photo if they want one.
- An email address, private unless they choose to show it.
- The boxes they own.
- A storage limit, never below what their own boxes give.

## Names

- One Cloudflare Worker, the users Worker at `users.commonty.org`, keeps the
  list of names and each account's ways in, as a Durable Object: it takes
  one request at a time, so two people cannot claim one name.
- Every claim is signed by the claimer's key and every invite by an admin
  (a guest's by the inviting member: games.md, Guests), and the list is an
  append-only log the clients check.
- Guests' names are in the same log and namespace (decided 2026-12-09,
  David): `invite-guest` (a member's, no admin, for the key a link's secret
  makes, open 7 days and only while the member is one), then the guest's
  own claim. A guest's names are linked to no email: the names table marks
  them, and the mail Worker refuses mail to and from them. There is no cap
  on a member's guests or guest invites (decided 2026-12-19, David). A
  guest invite holds no name: the name is taken only by the guest's claim,
  when sign-up completes, and is held for good from then. Guest claims are
  paced per inviting member and per source address in the users Worker's
  memory only (like password sign-in tries), never stored; a member's
  count is spent only by claims taken, failed tries count against their
  source and key. `close` is the
  guest's own end of its account; an admin's remove works as for anyone.
  The guest's sign-up in the app takes the name with the link's key (held
  as for a member's invite), registers the device as the one way in under a
  root made on the device and never shown, and asks for no password,
  recovery key or email (games.md, Guests).
  Either way the names stay held. A Worker that lies can
  refuse or delay a claim, never give a name to another key.
- Limits, so nobody squats names or grows the log: an account renames at most
  once every 30 days and keeps at most 5 old names, then renaming is refused
  (old names are never freed, so nobody can take one to pass as its owner). A
  member has at most 5 invite requests open; admins can decline them. Time is
  the Worker's stamp on each entry, which must never go back.
- Copies (decided 2026-12-14, David). The users Worker orders the log and
  nothing else does, but it is no single place the log lives:
  - The Worker signs the log's head with its names key (fleet.json
    `usersNamesKey`): how many records, the chain's hash after the last and
    that record's time, with every page of `GET /v1/log`
    (`wire::SignedHead`). A copy counts only up to a head the Worker signed,
    so nobody else orders records or stamps their times.
  - Boxes keep a checked copy on disk (the network keeper, `kept.rs`), fed
    by the Worker and over the live change feed, and serve it to their
    members' devices with its head; they only store and pass it on.
  - Devices keep the log they checked on disk (`users-log.jsonl`, with its
    head beside it) and refuse a log shorter than it or another history. A
    fetch checks only the records it brings, and nothing is locked while the
    Worker is asked.
  - A device reads the Worker and the boxes' copy, and takes the longest
    log under a signed head. With the Worker out of reach it reads the copy
    alone, and boxes read their own copy for chains, roots and removals.
  - A damaged log is cut to the records before the damage and read again; the
    device decides nothing on less than it had seen: not less than its newest
    signed head, nor than the last record it could still tell. Records that
    came without a head (the Worker sends one with each answer; one that
    leaves it out can be old or false) are kept in the same file: a removal
    among them counts at once and has to outlive a restart, so it must be on
    the disk before a head comes, and a file apart could be damaged as well.
    So of records no head covers, the last two may be missing after damage
    to the one before the last, until the Worker shows them again.
  - Two signed heads that do not chain are the Worker's own two histories.
    Devices and boxes compare heads over the feed; one that finds two keeps
    the proof, takes no more of the log, and every device of the fleet says
    so until the admins act.
  - Boxes serve their copy to anyone, as the Worker serves the log: a
    device not in any account yet (about to recover) reads it there. The box
    answers `users-log` (a get, from a record) with exactly the Worker's
    page, up to the newest head the Worker signed that it holds; at most 500
    records a page, 60 pages a minute to one asking key, 600 in all.
  - A device decides on a log only while its newest signed head (or its last
    read of the Worker) is at most a day old; older, it only shows it.
  - With the Worker out of reach, ordered steps wait: password sign-in,
    replacing the recovery key, admin steps and the names log. No other
    server orders anything. Recovery goes through the boxes at once: the
    device reads the boxes' log, the recovery key adds it to the chain at
    the root the boxes' copy holds, and the users Worker's step adding the
    device is signed then, kept on the device (`users-pending.json`) and
    sent at every unlock and sync until the Worker takes it.
  - Adding a device from another goes through the boxes too: a box keeps
    a join as the Worker's mailbox does (the new device's request and its
    co-signature of its way, the approving device's answer and the boxes it
    seals to the new device), each written once by whose it is and checked
    by whoever reads it. The approving device signs the users Worker's step
    adding the way and keeps it, as for recovery, until the Worker takes it.
- Accounts are their own Rust crates: `accounts-core`, the pure rules (names,
  the log, who may sign what, invites and approvals), and `accounts`, sign-in
  and talking to the Worker. The Worker is Rust too (workers-rs), using
  `accounts-core`, so the rules exist once.

## Signing in

- There is no owner setup, in the app or anywhere. The admin's machine makes
  the first invite with `commonty account first-invite`, signed by an admin
  key fleet.json trusts, only while no account exists; it prints the code,
  which the admin hands over. The first person joins with it like everyone
  and so owns the fleet. A new first invite replaces the open one (a lost
  code), and the first account's sign-up ends any left, so the admin key
  invites no one after that. The admin key signs for the fleet's key, which
  is no one's account and only ever signs that invite.
- Every later account joins by an invite an admin signs, with a code the
  invitee is emailed. Sign-up picks the username first: it is held for that
  invite for 30 minutes (one name per invite; picking another drops the old
  hold), never written into the log until sign-up completes, and nobody else
  can take it meanwhile. Then the ways in.
- At sign-up one device is enough: the recovery key counts as the second way
  in, and the account reminds its owner until a second device or a security
  key is added. The key is made and shown before anything is created, and
  two of its groups, picked at random, are typed back first; the app keeps
  it in memory until the account is made with it, so an error on the way
  never loses it (a try that stopped after the users Worker took the
  sign-up goes on from there). A new key from a replacement is typed back
  the same way.
- Every 90 days (`RECOVERY_CHECK_DAYS`) a device asks for the recovery key
  once, to check it is still at hand: typed, it is compared with the root in
  force and nothing changes. This is apart from the reminder about ways in.

- Two ways in from the start, on different devices: each unlocks the account
  on its own, and the account warns while it is down to one. A way in is an
  approved device (the app on a computer or phone), a security key, or a
  passkey where the app can use one itself.
- A new device is approved from one already in, with a QR code or a typed
  code, as Signal, WhatsApp and Apple do (Adding a device, below). It then
  unlocks with its own login: Face ID, fingerprint, Windows Hello or PIN.
- Passkeys only where the app runs them itself: Android (Google Password
  Manager and others) and Windows (Windows Hello, a phone). Security keys
  (YubiKey and similar) everywhere, talked to directly. A passkey or security
  key unlocks the account's keys itself (WebAuthn PRF, hmac-secret). Mac and
  Linux apps cannot use built-in or synced passkeys without a paid Apple
  account or a browser page, so they use approval and security keys. No
  passkey step ever runs in a web page.
- Passkeys and security keys belong to their own host, `id.commonty.org`
  (the WebAuthn relying party), not to commonty.org: members' sites are
  served under commonty.org (compute.md), and a page on a sibling name may
  ask for keys belonging to the whole domain, and so their PRF output. Keys made
  before the move (for commonty.org) still sign in once: the app then makes
  the key again for id.commonty.org and asks for the old way's removal.
  That fallback is taken out before any site goes live.
- A password, optionally, through OPAQUE: the password never leaves the
  device, and every guess goes through the Worker, which allows a few tries
  (five) and then locks (an hour, doubling with each try after, up to a week). It must be at least 12 characters, pass a strength estimate
  of 10^12 guesses (zxcvbn), and not be on a common or leaked password list
  shipped with the app.
- Passwords and PINs, against a Worker that guesses (decided 2026-12-14). The
  users Worker holds the OPAQUE files, so Cloudflare or a bad deploy could
  guess offline; each guess costs the key stretching the device runs:
  Argon2id, 128 MiB and three passes (`password::STRONG_KIB`,
  `STRONG_PASSES`), 0.19 s on the admin's laptop (Ryzen 7 8745HX), under a
  second on a modest phone. Those settings are the device's alone and never
  on the wire: a password registered before (argon2's default, 19 MiB and
  two passes) still signs in, the app trying the strong settings and then
  the old on the same answer (one guess either way), and the device that
  signs in with it registers it again under the strong ones, a new password
  way that replaces the old. The Worker also counts sign-in tries in its
  memory (`limits.rs`): 10 a name in 10 minutes and 30 a source (an IPv6
  /64) an hour, before a guess is spent or anything is written. The Linux
  fallback with no TPM and no keyring (a file sealed with the PIN) takes the
  same Argon2id; a file sealed under the older settings opens and is sealed
  again. A TPM keeps its own lockout.
- A recovery key, saved by the person. It can be replaced from a device
  already in (Settings, Account), with the current key typed: a new key is
  shown in the same form as at sign-up, the person confirms it is saved,
  and only then is anything changed. Devices never hold the master key, so
  the current key is needed to sign the hand-over (storage.md, Replacing
  the recovery key).
- Signing in happens once a sitting, not once a service. The device's key is
  in its secure hardware and works only after Face ID, a fingerprint, Windows
  Hello or the device's PIN. One unlock, when the app is opened,
  signs in to every service.
- It locks again when the app closes, when the computer or phone
  locks, and after 30 minutes idle (changeable per device).
- Before any of these locks the window saves what was typed last, for at most
  2 s (1.5 on Windows); then it locks, whatever the window holds or answers.
  Before the idle lock it does so a round ahead. A lock the person asks for
  waits for a change in Files that is not done yet, 2.5 s at most, and then
  asks. Nothing is written while locked. A draft is saved
  within a second of a pause anyway (`app/tauri/src/leaving.rs`).
- Some actions ask again even while unlocked: revoking a device, deleting for
  good, changing passkeys, and sharing private data with someone new.
- Keys are only unlocked by the Commonty app (app.md).
- Email goes to a member's own outside address for two things only: an
  invite, and a new way in added to the account (accounts' Worker hands each
  to the mail side; email.md).
- **No answer.** A sign-in step waits at most 15 seconds for the services, all
  its calls together and at most 10 for any one, so that the boxes' copy of
  the log still has a turn when the users service says nothing. Time spent
  stretching a password does not count. Then it says Commonty's servers cannot
  be reached, and the same button tries again. A request given up on may still
  arrive, as with any timeout: a sign-up goes on from where it stood.

- **A phone without a screen lock** can make no key that needs the person,
  so before any way in it says to set one, with a button to Android's screen
  for it, and goes on by itself once there is one. It never makes a weaker
  key instead.

## Adding a device

Decided with David 2026-12-22, after adding his phone with app 0.12 went
badly: the phone asked for his username and then showed a code his laptop
could not scan.

Two directions, one protocol (`commonty_storage::adding`, over the join in
storage.md):

- **The signed-in device shows the code** (the usual way, for a phone).
  Settings, Account, Add a device shows a QR code at once, with a 16-letter
  code under it. The QR code is `https://commonty.org/add#<code>`: the code is
  after the `#`, which no server is sent, so a phone's camera app opens
  Commonty where it is installed and the download page where it is not. The
  new phone's first screen offers **Scan a code from your computer**; no
  username is typed.
- **The new device shows the code** (a computer with no camera). No username
  is typed: the signed-in device scans or types the code and tells the new
  one whose account it is.

Then, in both:

1. The new device posts its request (its keys and name, MACed with the code's
   secret, as any join) and a commitment to a random number.
2. The signed-in device takes that request, the only one it will approve, and
   posts a random number of its own.
3. The new device posts the number it committed to. Both screens show six
   digits made of the two numbers, the request and the account.
4. The signed-in device says what is asking (its name and kind) and asks.
   **No** is the default. **Approve** lets in that request and no other.

The messages are in the join mailbox (the users Worker's, or a box's when it
is out of reach), each written once, under names derived from the code's
secret. The account's name and the number of the signed-in device are kept
where an owner's device writes and anyone with the name reads, as an
approval's box list is, so boxes built before this keep them too. No new
cryptography: BLAKE3 keyed MACs, key derivation and a commitment, and the
join's sealing.

The short code is a 72-bit secret with a check letter. A code is good for 5
minutes and one device; the signed-in device refuses it after that and takes
its messages away, as it does on No or when the screen is left. A new device
waits at most 10 minutes. 72 bits are far more than can be searched in that
time, by the users Worker or anyone else.

Threats, each with its test (`core/storage/store/tests/adding.rs`,
`app/device/src/e2e_adding.rs`; the order of the messages is modelled in
`proofs/model/Accounts/AddDevice.lean`):

- The users Worker, a box or anyone in the middle swapping a key, a number or
  the account's name: every message is MACed with the code's secret, which
  none of them has (`a_swapped_key_or_changed_message_is_refused`). The new
  device also checks the account against the users log before asking, and
  takes an approval only from it
  (`an_approval_of_another_account_is_refused_by_the_phone`).
- A photograph or a shared screenshot of the code: it gives nothing without
  the press on the signed-in device, and the request shown there is the one
  the person must recognise.
- Someone who used the code first: the person's own device is told the code
  was already used (`a_second_phone_with_the_same_code_is_told_it_was_used`),
  and theirs shows digits it does not.
- Someone who holds the code and stands between the two devices, showing each
  its own messages: they must commit to each side before learning the other's
  number, so the digits differ but for one chance in a million
  (`a_thief_between_the_two_cannot_make_the_digits_agree`).
- A request put in place of the one on screen, between looking and pressing:
  not approved, and the new device is told
  (`a_request_put_in_place_of_the_one_shown_is_not_approved_and_the_phone_is_told`).
- A name written to mislead on the approval screen: control and
  text-reordering characters are dropped and 40 characters shown
  (`an_older_app_s_request_is_shown_without_digits`).

What it does not stop: a person who presses Approve for a device that is not
theirs, without looking at the digits.

The 0.12 app, for one release:

- A 0.12 phone and a new computer: the phone cannot use the computer's QR
  code (it has no scanner before signing in; its camera app opens the
  download page or the newer app). Update the phone, or on the phone type the
  username and show its code, which the computer takes under "Or the new
  device shows a code". There are no digits then, and the screen says so.
- A 0.12 signed-in device and a new computer: the new computer's code needs
  the username for the older app, which says no device is waiting. The new
  computer's screen offers to type it ("The other device says no device is
  waiting?"), and the older app then approves as before. It cannot show a
  code for a new phone: update it.

## Losing things

- A lost device or passkey: any other one adds a replacement.
- A forgotten PIN, or a TPM cleared (its key gone; the lock screen says so):
  "Forgot PIN? Sign in another way" on the lock screen, with the same
  account's password, passkey, security key, another device's approval or
  the recovery key. A new device key under a new PIN and new storage are
  made beside the old ones and take their place only once that sign-in
  succeeds; what was saved while locked comes along (it is sealed to the
  account, not the device), and the old entry stays in Devices, where the
  person removes it as any device's. The app may stop at any point: the next
  start goes on, and what was replaced stays in `again/old` until every save
  in it is in the new storage (`app/device/src/again.rs`); setting up once
  more carries it along. Files saved while unlocked and not yet uploaded open
  with the old key alone and are lost: the screen says how many before the
  person signs in, from a number storage keeps beside its catalog
  (`core/storage/store/src/unsent.rs`). Nothing resets or wipes a device without a
  sign-in. Tested end to end with real boxes, the Worker's code and a
  software TPM (`app/tauri/src/e2e_recovery.rs`).
- A new PIN (Settings, This device): every key kept under the PIN goes under
  the new one, the device's own last, and the spare ones a setting up again
  left go. Stopped before that, the PIN it had still opens the device; the
  next unlock takes away what is under any other (`app/device/src/devkey.rs`).
  Passwords' keys stay while an unfinished entry or a password made lately is
  sealed with them
- Passkeys all lost: a device already signed in can register new ones.
- A recovery key that may have been seen: replaced (Signing in). At the
  users Worker the account's root moves in one signed step, `rotate-root`:
  signed by the root in force, co-signed by the new root, which must be a
  key nobody uses or is waiting for, and by a vouched way (any listed way
  when none is vouched), all over this account, its old root, the witness
  and the step's number. The old root joins the account's removed keys, so
  it never speaks for the account or anyone again, and signing in with it
  is refused. Whatever it asked (below) is dropped, and so are the ways no
  vouched way brought in; with none vouched, the witness alone is vouched
  from then on and every other way is dropped. The account's storage name
  (the first root) is kept beside it, since the root no longer names it; an
  account rotates at most 32 times (`MAX_ROTATIONS`, as many hand-overs as
  a storage chain takes). The app signs the users Worker's step, saves it on
  the device and sends it first: the users Worker takes one rotation of the
  old root, so a second device replacing the key at the same time stops
  there and the boxes never split between two new keys. Then it hands over
  at the boxes and tells the storage Worker. A saved step not yet taken is
  sent at every unlock and sync; one refused for good is dropped. The app
  says done only when every box, the storage Worker and the users Worker
  hold the new key, and what is left otherwise; Settings shows the
  replacement unfinished while the users Worker and the boxes disagree,
  and Finish (both keys again) takes it on from wherever it stopped. The
  step names no name, so the names log's rule cut-over (records before
  `RULE_CUTOVER` meet only the first name rule) does not touch it.
- Vouched ways. The first device is vouched for, and so is any device a
  vouched way adds; the recovery key, or a way it added, adds unvouched
  ones. Only devices are ever vouched or witness a rotation: a password,
  passkey or security key never is, so learning a password with the old
  recovery key gives nothing. A rotation step is good for a day (its number
  is the log time it is good until).
- Removing a vouched way is always asked first, then done by the same step
  of whoever asked once the wait is over:
  - From a vouched way (or a passkey, password or security key a vouched
    way added): a day (`DAY`). Any other vouched device (not the one asked
    of) may dispute it ("Not me"); a disputed ask is the recovery key's to
    decide, and the way that asked removes nothing more meanwhile. A
    device's step does not cancel it.
  - From the recovery key or an unvouched way: a week (`WAIT`, David's to
    tune). Any step of a vouched way cancels it; the app, on a vouched
    device, contests at every unlock and sync (a contest needs something
    to cancel, and these are asked at most once an hour).
  - The recovery key asking again for a way whose removal was contested:
    two weeks (`SECOND`), and not contested.
  - The recovery key calls off any ask (`cancel-removal`), and completes a
    device's ask at once (`remove-way`). It never hurries an unvouched
    way's ask, or the old key would add a way, have it ask, and skip the
    week. A new root drops every ask.
- Who may do what. One function decides it (`signin::may`), for the
  users Worker's every step and request, by the state of the way that
  signs. The powers: use (reading, the daily heartbeat), password sign-in,
  contest, dispute, remove (asking or completing), grant (a new way, a
  password, any names-log step but the heartbeat) and redirect (the
  outside address, the mail key), and witnessing the recovery key's rotation.
  Sharing uses the same table: removing access uses remove; other access
  changes and MLS commits or package-taking use grant. Access reads,
  discovery, publishing one's own packages and rejoin requests use use.
  Clients also check pending-removal restrictions when replaying access
  history; private email holds are enforced by the users Worker.
  The controller (computers, game servers, jobs, boxes) asks the same: from
  the ask on, whoever asked, the device lists what the account has, stops
  computers and game servers, pauses a box and stops or cancels jobs. It
  starts, makes, changes, deletes, restores and grants nothing, and is told
  why; an operation has its place by name (`authority::stays_open`), and one
  without a place is not open. Once removed it asks nothing. What runs goes
  on, the account's other devices ask as before, and a removal called off or
  contested gives the device all of it back.
  Before the controller's release of 26 December 2026, it did not look
  whether a removal was waiting: a device asked to be removed could go on
  making, changing and deleting computers and games, sending jobs and adding
  boxes until its removal was finished. A device already removed could still
  read, and cancel, the jobs it had sent itself. Both are mended since then.

  ```
  state of the way             use  sign-in  contest  dispute  remove  grant  redirect  witness
  the recovery key (root)      yes  yes      yes      yes      yes     yes    yes       -
  no ask of it or by it        yes  yes      yes      yes      yes     yes    yes       yes
  its removal asked            yes  no       yes      yes      (2)     no     no        (1)
  its own ask disputed         yes  yes      yes      yes      no      yes    yes       yes
  its removal held             no   no       yes      no       no      no     no        no
  its own ask held             yes  yes      yes      no       no      no     no        no
  any ask of the account held  as above, and no grant or redirect

  (1) only if the recovery key or an unvouched way asked, or the ask is
      contestable: the rotation drops it; not if a device asked.
  (2) it finishes an ask of its own made before its removal was asked, and
      asks or finishes nothing else: an ask back stops nothing begun.

  And holding: a hold link is mailed for a vouched way's ask only to
  addresses set neither by the way asked of, nor by the way that asked,
  nor by a way in its line of adds added within a week before the ask. A witness asked of by the recovery key may
  still witness (the rotation drops that ask).

  The worst case, proved: a dispute or a hold removes nothing, and a
  disputed or held ask is completed by the recovery key alone. Ways a
  target added before the ask can still dispute, set the outside address,
  and so receive the hold link at an address of theirs and hold the
  target's removal (the log cannot tell them from the owner's own devices
  that way approved). At worst that leaves the ask to the recovery key;
  it never gets an owner's device removed.
  ```

  A new outside address (not one of those left this week) is also
  refused once eight were left this week. A way that asked 256 removals
  since the last rotation asks no more; the recovery key is never counted,
  so one way's asks never stop it or another way from asking, cancelling
  or removing. Completing a held ask is the
  recovery key's alone; a way never disputes
  its own removal; the rules above (who asks, the waits) apply on top. So a
  way whose removal is asked never escapes it through a way of its own, and
  no single device silences the others: a stolen device asking to remove
  every other one leaves each of them using the account, contesting and
  disputing, and none goes before the day.
- Every device shows each removal waiting (Settings, Account, Removals waiting, and
  on Home when another way asked), with who asked and when it takes
  effect; the recovery key decides it there.
- "Is this you?" Each ask is also mailed to the member's outside address,
  in the style of a new-sign-in email: what is being removed, by which
  kind of way, and when it takes effect. An ask by a vouched way carries a
  "No, it wasn't me" link. The link is signed by the users key, names the
  account, the two keys and the times and no secret, works once, and
  expires when the ask would take effect. Opening it changes nothing (mail
  scanners open links); its button puts that one ask on hold. A held ask
  is decided by the recovery key alone; while it is held the way it would
  remove signs nothing, and the way that asked grants, redirects and
  removes nothing (the page says so). Whoever clicks, a thief's device is
  stopped: the one being removed, or the one that asked. The link never approves, removes or recovers
  anything: a hijacked inbox can at most delay a removal until the
  recovery key decides it. Every address changed away from in the last week is
  mailed too, so a way that changed it first, once or more, hides no ask;
  each change is itself an "Is this you?" to the address it leaves and to
  those, and at most eight new addresses are taken in a week (changing back to
  one of them always works), one change in ten minutes. A removal never
  carries a hold link to an address the way being removed set, or the way
  that asked set, or a way in its line of adds added within a week before
  the ask or since: neither holds its own ask or removal from an address of
  its own, and the owner's devices a stolen asker approved long before
  still get the link. A device's own access to files is cut at the boxes
  at once (storage.md); the mail says so.
- The wait, plainly. Today the old recovery key needs no wait at all; with
  it, someone holding the old key alone can still remove the owner's
  vouched ways and replace the key at the users Worker if no vouched
  device of the owner's unlocks or syncs for the whole wait. A longer wait
  protects an owner away longer; a shorter one lets an owner with only the
  recovery key replace it sooner.
- Steps go one by one: each sign-in step but the rotation must carry the
  number after the last, so none skips ahead and freezes the account. The
  rotation carries none that counts: the root in force signs it and is
  removed by it, so it never applies twice and no other step stales it.
  Records before `SIGNIN_CUTOVER` (the live log's first three) met the
  first rules, numbers only rising and a removal done at once, and replay
  under them.
- Room: between rotations an account adds at most 256 keys through
  vouched ways and 256 through the recovery key or unvouched ways, counted
  apart, so the old key's adds never use up the owner's room, and each way
  asks at most 256 removals (the recovery key is not counted); a rotation
  starts every count again and is never refused for room.
- Everything lost but the recovery key: it signs in, adds a device and uses
  the account at once, files included. To replace the key it asks to
  remove the lost ways, removes them after the wait, then replaces the key,
  witnessed by the new device, which alone is vouched from then on (it
  approves the others again). A lost device someone else holds can stop
  that by contesting; remove it from another vouched device if there is
  one.
- The recovery key lost, a device still in (decided 2026-12-14): a device
  another device approved asks for a new key from Settings (`ask-root`, the
  new key shown, two groups typed back, co-signing the ask). Every device
  shows the ask and can call it off (`cancel-root`), and so can the recovery
  key; the outside address, and those left this week, get an "Is this you?"
  mail. After `WAIT` (a week of the users Worker's log time) the device that
  asked finishes it with the new key typed once more
  (`rotate-root-by-device`): the old root goes as at any rotation (the ways
  no vouched way brought in with it), and the device hands over at the boxes
  itself, a link it signs and witnesses (storage core `device_hands_over`),
  which a box takes only where its own read of the users log holds the new
  root, and a device follows only where its log does. A rotation by the
  root, or the asker's removal, ends the ask. Older readers of the log do
  not know these steps: the users Worker takes them only once `ROOT_ASK` is
  `open`, after the app and the boxes that read them are released.
- Everything lost, recovery key included: the account and its files are gone
  for good. There is no admin reset, and nobody can take an account over. Nobody
  else can open its files either, unless the person chose a contact
  ("Recovery contacts: the spec", not built).
- A stolen device is revoked from any other device or passkey. It is cut off
  from its files at once: the boxes and the storage Worker refuse it. At
  the users Worker its removal waits a day as above (a week from a way the
  recovery key alone added), during which it grants and redirects nothing
  and removes no other device; the recovery key ends it at once. What is written
  next uses keys it never had; older data is not re-encrypted
  (storage.md, Key hierarchy, Revoking). What it had already cached cannot be taken back, so device keys
  live in the device's secure hardware and the cache is encrypted at rest.
- So each device has its own keys, never the owner's master key
  (storage.md, Keys).

## Recovery contacts: the spec

Decided with David 2027-01-01, not built. It changes the rule of 2026-12-14 that nobody else can
ever open an account's files: now nobody can **unless the person chose them**.

**What the person sees**

- Settings, Account, **Recovery contacts**: off until someone is chosen. A contact is a member of
  Commonty. The person picks the contact and the wait: 30 days, or 14, 60 or 90.
- **Three layers**, each only able to take away from the one above:
  1. On or off for the whole account.
  2. A switch for each app. Off means its things stay the person's alone.
  3. Inside an app, what that app lets a person keep back: a Hidden photo, a folder, a note. Hidden
     things are always out, until the person puts them in there, in that app. An album or a folder can
     be kept back as well.
- **Passwords starts out** (David, 2027-01-01), with its switch beside the others for whoever wants
  it in. It joins once it can say what is kept back, down to one login.
- An app that is new to the account starts out, and the page shows it as not chosen yet.
- The contact can **look and save copies**. They can't change, delete, send, sign in as the person,
  add a device, or see what other people shared with the person.
- **Asking**: the contact asks in their own app. Every device of the person shows it, and mail goes to
  the inside and the outside address, at once and again during the wait. "No" on any device, or with the
  recovery key, ends it; the contact can ask again only after as long a wait. With no answer it opens
  when the wait is over. The person can also open it at once, and close it again whenever they like.
- **A printed page**, with or without a contact: what Commonty is, where the recovery key is kept (the
  person writes that in by hand; the page never holds the key), who the contact is, and what to do first.

**How it holds**

- The personal space has one key for everything (storage.md, Key hierarchy), so that key is **never**
  given to a contact, in whole or in part: no switch could hold then.
- Each app that is in has a **contact space** of its own, made as an album is: its entries point at the
  person's own files and carry those files' keys, wrapped under that space's key. Nothing is copied.
  What is kept back has no entry, so the contact's key cannot open it.
- One function in core decides what goes in. An app says of each thing whether it is kept back; where it
  can't say, the thing stays out. An app without that answer can't be switched on.
- Taking something out, hiding it, or switching an app off ends its entry, and the space's key is
  replaced, so the part the contact holds opens nothing later. The app says done only when that is so.
- The space's key is in **three parts, all needed**: one sealed to the contact's account, one with the
  users Worker, one shared out among the boxes so that a majority must agree. The Worker and the boxes
  each give theirs only after the wait, each by its own count of time, and only if no "no" is in the
  log. So neither the contact, nor Cloudflare, nor the boxes, nor any two of these three can open it early.
  All three together could: that is the cost, and the page says so in a sentence.
- The boxes also refuse the contact every read before then, and read only what the entries name after.
- Asks, answers and openings are steps in the account's signed log, so none can be hidden from a
  device that reads it.

**Threats, each with a test**

- A stolen, unlocked device names the thief as contact: naming needs the unlock again, is told to every
  device and by mail, and counts only after a week, in which any other device or the recovery key ends it. A device
  asked to be removed can't name one.
- A contact's device is stolen: an ask still needs the wait, and is told as any other.
- A wrong clock at the Worker, the boxes or the contact: only ever makes it later.
- The Worker or the boxes hide the ask from the person: the other refuses without the person's log
  showing it was there for the whole wait.
- The person was offline for the whole wait: it opens. That is what it is for, and the page says it.
- A thing is hidden while the contact is looking: it closes at the next read, and what was saved stays saved.
- A new recovery key, a removed device, a contact who leaves or closes their account, and an app added later.
- An old app that doesn't know of contact spaces can't put a kept-back thing into one.

**Done when** the rule "never early, never what was kept back" is proved on the model and tested with real
boxes and Worker, and somebody with only the printed page and their own account opens a test library.

## Access

Decided 2026-12-05 (David). One ladder for every service, defined here
once; each service says what its rungs mean and checks them at its edge.

- The ladder, each rung holding the ones below it:
  - Read: see it.
  - Comment: read, plus discuss and organise: issues and labels in Git,
    comments on albums.
  - Write: change content: push and merge in Git, edit files.
  - Manage: settings and sharing. GitHub's maintain and admin both land here.
  - Owner: delete and hand over.
- A grant is who, how much and where:
  - who: a person or a team;
  - how much: a rung, up to Manage (Owner comes only with the owner role);
  - where: one thing (a repository, a folder, an album), a whole service
    within the organisation ("all of Acme's Git"), or everything.
- A person's rung at a thing is the highest that reaches it: their role's
  default, their own grants, and their teams' grants, each where it covers
  that thing. A grant on a whole service does not reach another service; a
  grant on one thing reaches nothing else. A contractor given Write on Git
  only sees Acme with a Git section and nothing else.
- A grant is made, changed or taken back by someone with Manage over all of
  where it lands, never above their own rung there. Nobody grants to
  themselves or to a team they are in, or puts themselves in a team: nobody
  raises their own rung. Taking back one's own grant, or leaving a team, is
  always allowed.
- A personal account works like a one-person organisation, its owner the
  person: sharing your own repository, folder or album with someone is one
  grant on one thing, the same mechanism.
- Each account has a kind: a person, an organisation, or a guest. A guest
  is someone a member invites by link to particular things, game servers
  first; it has no storage, no mail and invites nobody, and loses access
  the moment it is revoked (games.md, Guests). It creates nothing, with one
  exception (David, 2026-12-20): issues in a Projects project it was added
  to, which land in triage and count against the project owner's storage,
  not its own (projects.md, People, roles and guests). A guest
  takes a normal username from the names log (Names), on the member's
  invite alone, and keeps its account until it closes it or an admin
  removes it.

Programs, computers and sites are not granted rungs: they use limited keys,
which lend part of a person's rung and never more (limited-keys.md).

### The access record

- Every organisation, and every person who shares something, has one access
  record: an append-only chain of signed changes (roles, teams, grants,
  settings), each signed by a device of an account whose rung allows the
  change. The users Worker keeps and orders it beside the names log and
  checks each change with the same rules (`accounts-core`, `access`); every
  device and box checks the whole chain again. A Worker that lies can
  refuse, delay or hold back the newest changes, never make one: devices
  keep the newest record they have seen and send it with their writes.
  The Worker orders each record: it signs every change's place (the
  record, the index, the change's hash and the one before) with its names
  key (fleet.json `usersNamesKey`), and devices and boxes take a change
  only with that signature, chained onto what they hold, what they kept
  winning at its own indexes. Two signed changes at one index are the
  Worker's own two histories: the record fails closed and says so
  (proofs/model `Accounts/Order.lean`).
- Every service checks writes at its edge: a write counts only when its
  signer's device belongs to an account whose rung at that thing allows it,
  in the newest access record the checker holds. There is no admin override
  and no box is trusted: boxes only see ciphertext and signed records.
- Git adds rules of its own on top of the ladder later (per-folder write
  rules, branch protection); they only ever narrow what a rung allows.

Kinds of things: Files, Git, Photos and Movies have names in a record; any
other kind has a number (`kind-4` to `kind-15`), and every version folds it the
same way: its grants, key sets and epochs count, so all keys come out alike on
every device, box and Worker. A version with no place for a kind does not show
its things, and that is all: a new kind needs no step of its own before it is
used. Versions from before this rule refuse a record that holds such a kind, so
nobody makes the first one while any of them is in use: an app says how many
kinds it knows when it reads a record, the users service keeps that for each
device (written when it changes and once a week, gone with the device) and
answers with the least among the apps of the record's people. A device it has
not heard from counts as an old app for the first 37 days it asks (30, and the
week a kept answer may be old), as it may only have been off; after that only
those heard from count. A box says it in what it tells of itself. A screen offers a new kind once all of them know it
(`Device::takes_kind`), by itself. A change nobody here can read at all is another matter, as it may be the
one that takes somebody out: a device leaves that record alone and goes on with
the others, and a box gives nobody anything by it, rather than by the record as
it was before.

### Keys follow grants

- An organisation's read keys come one set per service, and one per thing
  where a grant is narrower than its service. A thing with its own keys is
  encrypted under them, everything else under its service's.
- Each set goes to everyone whose rung reaches all of it, and to nobody else:
  a person only ever holds keys for what they are granted. The keys are
  shared with those people's devices through MLS (RFC 9420), one group per
  set.
- Each set has epochs. When someone stops reaching a set (a grant taken back
  or narrowed, a team left, removed from the organisation) it moves to a new
  epoch they never get: new data uses it, and older data stays as it is, as
  for a revoked device (storage.md, Key hierarchy, Revoking). Being given a
  set reads what came before, through the epoch chain. Lowering a rung without losing Read changes no keys: writes are
  checked against the signed access record, not against keys.

## Declared accounts

Decided with David 2026-12-20. An account the fleet's config declares joins
without an invite: today the `test` kind, the account agents check app
builds with ([test account](../internal/test-account.md)); a resettable
public demo account is meant to be another kind of the same mechanism.

- `fleet/accounts.json`, committed beside fleet.json, lists them: the
  fleet's key, a serial, and for each its kind, its username, its key
  (`account`) and the
  bytes of files it may keep. `fleet/accounts.json.sig` is the file's SSH
  signature by a release key under its own namespace,
  `commonty-declared-accounts` (`commonty account declare`, `undeclare`).
- `commonty account publish-declared` puts the file and its signature, as
  committed, into the users log as one `declare` record. Every reader of the
  log (the Worker, devices, boxes, the controller) checks the signature
  against fleet.json's admin keys (the keys every reader already trusts for
  the log's first invite), the serial against the last, and the rules below,
  on its own replay (`core/accounts/worker/src/declared.rs`). Every admin key
  must be a release key (the `fleet-keys` check; today both lists are the
  same two keys), and `declare` signs only with a key in both.
- The key is an invite's key: `declare` makes an invite code and writes it to
  a file of its own, never printed. Sign-up is the app's own, with that code;
  a declared key may claim only its declared name.
- Visible: the log names the kind, so every device sees it; the admin page
  shows it as Test and offers Remove.
- Restricted: a declared account never invites (members, guests or invite
  requests), renames, founds an organisation or becomes an admin; admins'
  checks of box ownership refuse a record naming it, and its app adds no
  box; its storage is the declared allowance, which its app enforces
  (fleet-wide limits are not enforced by boxes for anyone yet, Storage
  limits). It reads only what is shared with it, as any member.
- Removable: an admin removes it from the app at once (a names-log
  removal: the name stays held). A later file that leaves it out ends it the
  same way when published; one never signed up loses its way in.

Threats, each with its test in `core/accounts/worker/tests/declared.rs`:

- A forged declaration (another key, the users log's own namespace, text
  changed after signing, another fleet, an Ed25519 record in its place):
  refused (`a_forged_declaration_is_refused`).
- A replayed or older declaration, to undo an end: the serial must grow
  (`a_replayed_or_older_declaration_is_refused`).
- A declaration removed, then added again (the same key, or the name for a
  new key): an ended key never returns and a declared name stays its key's
  (`a_declaration_removed_then_added_again_does_not_come_back`,
  `a_declaration_ended_before_sign_up_takes_its_way_in_away`).
- A test account trying to invite, ask for invites, invite guests, rename,
  found an organisation, propose an admin or be made one: refused, and a
  log that holds such a record does not replay
  (`a_test_account_cannot_invite_become_admin_or_grow`).
- A test account adding a box: its ownership record does not check out
  (`a_test_account_owns_no_box`).
- Name squatting: nobody else holds, claims or renames to a declared name;
  a declared key takes no other name; a name or key already in use, or held
  for 30 minutes by another invite, is never declared
  (`nobody_squats_a_declared_name`).
- A declared account becoming the fleet's owner: refused before the first
  account (`a_declaration_before_the_owner_is_refused`).
- An admin's removal undone by a later file still listing it: it stays
  removed (`the_owner_removes_a_test_account_at_any_time`).

What this does not add: the release keys already sign every app and box
release, which can change any rule; a declaration grants them nothing they
could not ship. Readers built before `declare` existed refuse a log holding
one, so the app and boxes that know it go out before the first is published.

## Organisations

- Anyone with an account can create an organisation. An organisation is an
  account made of accounts: a name in the same space as usernames, a
  profile, and people with roles and grants. It owns things from every
  service (folders, repositories, albums, what comes later), not whoever made
  them.
- Roles are default rungs for everything the organisation owns:
  - Owner (rung Owner): deletes the organisation and hands it over; there may
    be several. Owners promote, demote and remove anyone, other owners
    included, but never the last owner. Its storage is theirs where the
    organisation uses the owner's.
  - Admin (rung Manage): changes settings (the apps hidden in its space
    among them, app.md, Apps), teams and grants, and promotes,
    demotes and removes members, guests and other admins (making a member an
    admin included). Never touches an owner or makes anyone an owner, and is
    never responsible for its storage.
  - Member (rung Write): reads and writes everything it owns.
  - Guest (rung Read): reads what it owns and changes nothing. Guests hold
    read keys only and add nothing to storage.
  - Nobody raises their own role.
- Someone can belong with grants only and no role (a contractor on one
  service, a friend on one album): they reach only what is granted.
- Teams are groups that get grants: made, filled and removed by admins and
  owners. A team holds no keys of its own; its people get the keys its
  grants reach.
- Removing a person from the organisation, or their leaving, takes away
  their role, every grant and every team at once.
- Ownership passes on by itself when no owner is left: the last owner's
  account closed (after its 90 days), or no owner signed in for a year. It goes
  to the active admin who has been one longest, else the active member who has
  been one longest, never a guest or someone with grants only; with nobody
  active, the organisation closes as an account does (everyone may keep a
  copy). The new owner can hand it on. Active means signed in within the
  year: each sign-in leaves a signed record in the names log, at most one a
  day.
- Its storage comes one of two ways:
  - The owner's: everything counts against the owner's limit.
  - Shared: usage is split equally across the members' limits. If one member
    is full, the organisation takes no more until there is room, and everyone
    is told.
- There is one kind of organisation. Family and work are starting settings,
  each changeable later:

  | Setting | Family | Work |
  | --- | --- | --- |
  | Storage | Shared | The owner's |
  | A leaving member's things | Go with them | Stay |
  | Who can remove a member | Owners, or themselves | Owners and admins |
  | Sharing | Everything with everyone | Everything with everyone |

- No caps on size, for now.
- In the app, each organisation is a space (app.md, Spaces): the header's
  switcher moves between the person's own and each organisation they belong
  to, and the whole app shows that space's things and the services they
  have there. Someone with grants only sees what they were granted, and only
  those services: a contractor with Git sees Acme as Git alone.
- Adding somebody to an organisation invites them, at a users service with
  invitations (`core/accounts/worker/src/invited.rs`): they are no member,
  hold no key of it and see nothing of it until they say yes. Home and
  Settings, Organisations show them the invitation, with who sent it and what
  it gives: Accept or Decline. The organisation's page shows them as Invited,
  then Accepted, with Withdraw. A yes is to that one invitation; after it the
  first device of anybody who may add people takes them in, with its next
  sync or when it opens the page, and their keys follow. A team with somebody
  who is not in the organisation is not given all of it. What a device signed
  counts while it is one of theirs: with it gone, the person is asked again,
  and an invitation of the inviter's is none any more. Anything taken from
  the person in the organisation ends the invitation from before it too. Tests:
  `an_organisation_founded_shared_with_git_only_and_left`,
  `an_invitation_signed_by_a_device_since_removed_is_asked_again`,
  `nobody_comes_back_by_an_invitation_from_before_their_access_was_taken`.
- At an older service adding is at once, and an organisation is joined by the
  person's own yes on their side only: until then their devices
  take no part in its private network, and its game servers are asked about as
  anybody's (games.md). Everything else of it is theirs as before. Home says
  that it waits, and Settings, Organisations asks once: Accept, or Leave. Its
  founder is not asked, nor is someone with grants to parts of it only, who is
  on no network of it. The yes is in the person's sealed Friends file
  (`agreed`, people.md), for all their devices, and ends when they leave or a
  device of theirs sees them out of it: added again, they are asked again.
  Test: `an_organisation_is_joined_by_the_persons_own_yes`.
- Settings has one Organisations tab: every organisation the person
  belongs to (its name, its icon, their role), in two groups, Family and
  Organisations (work), each with its own heading and its own New; a group
  with nothing in it is left out. Opening one shows its settings: People (add a person, choosing
  what and how much), Teams, each person's grants and role, storage (the
  owner's or shared). A leaver's things stay with it; taking them along
  comes later, as a feature of its own (2026-12-26).

## Closing an account

Decided with David 2026-12-19 (for the privacy policy); built
(`core/accounts/worker/src/closing.rs`, `core/storage/net/src/closed.rs`,
the app's Settings, Account).

- The owner closes the account in the app: Settings, Account, Close
  account, which says what follows. For 90 days (`CLOSE_SECONDS`) they can
  still restore it or download everything in it, from any of their devices.
  After 90 days every piece of their data on every box is erased for good,
  and every record about them that can be erased is.
- Only the recovery key closes an account (chosen 2026-12-19). A device, a
  passkey, a security key or a password never does, so a stolen device or a
  guessed password cannot close an account for good. Someone who lost the
  recovery key replaces it first the way a lost key always is (a device
  asks, a week of log time every device can call off, an "Is this you?"
  mail: Losing things), then closes with the new one: the device path is the
  lost-key path with its wait, not a second way to close. Why the key and
  not a device with a wait of its own: the key is the root that already
  decides what a device cannot (a disputed removal, a held ask), a thief
  with only a device has no way to it, and a wait on closing would be a
  second waiting protocol to prove where the lost-key one already is. The
  close is mailed at once ("Your account was closed": until when it can be
  restored) to every address that would hear of a removal (the current one,
  those left within the week, the sign-up one), and again to the current
  one a week before the deadline, so a closer with a stolen recovery key is
  noticed, and any device restores the account (which takes the reminder
  back).
- The steps are records in the users log, each with the account's next
  closing number, so an old close is never taken again after a restore:
  - `close-account`, signed by the root in force. Not for the fleet's owner
    (the fleet needs one) or a banned account (a ban's end is the
    admins').
  - `restore-account`, by the root or any way of the account that may grant
    (signin::may), while the log's time is before the deadline (the close's
    log time plus 90 days).
  - `expire-account`, signed by nobody: the rules take it only once the
    log's time is at or past the deadline, so it gives nobody any power. The
    users Worker writes it itself, at the first request or alarm after the
    deadline, and stores it before answering anything. It is final: nothing
    restores the account after it. A closed account an admin removed
    meanwhile still expires, and is erased then.
- While closed the account reads and downloads what it has (Download
  everything asks for the device again, as revoking does, then writes every
  file, its mail and photos included, to a folder the person picks; the app
  offers it, and its backend allows it, only while the account is closed), keeps
  its ways in (approving a device to download on,
  removing a stolen one) and restores itself; everything else is refused
  wherever the checked log is read: uploads and changes at the boxes, the
  names log, access records, shared content, jobs and computers, mail in or
  out. Its boxes leave the fleet at once, as at a ban; restored, it adds
  them again. Its computers go to their boxes' Trash, each box noting by
  signed time when it heard; restored, they come back, stopped. After the
  expiry the control Worker orders them purged once its own clock is 90
  days past when it first saw the close, and each box purges only once
  signed time is 90 days past its note. Signed in to a closed account, the app shows only "Your
  account is closed", with Restore and Download everything.
- At expiry the account leaves the members (its names stay held, as a
  removed account's) and its ways are dropped. The users Worker erases what
  it keeps about it: its outside addresses (after one last notice, "Your
  account was erased", to its current address, after which the mail side
  drops that address from Cloudflare unless another account's current,
  sign-up or still-hearing address is the same in any case, asked again
  when it is sent), password file, mail key,
  guess and sequence counts, asks held from email, notices waiting, its
  ways' MLS key packages, its Git visibility rows and its own access record.
  Its notices still waiting go, found by the account they are about, never
  by an address. The tables the storage Worker and the mail side read say
  it is purged, so they drop its account chain and its mail.
- Boxes erase its space (every piece, record and catalog: its files, their
  history and deleted versions, its mail, its public Git copies) and what
  other boxes sent for it, on every disk, only when both hold: the log they
  check whole holds the expiry, and signed time says 90 days passed since
  that box first saw the close. Signed time is what storage's retention goes
  by (storage.md, Closing an account; storage-retention's Verifiable
  retention time): Roughtime from the three
  pinned independent operators, all three answering a challenge the box
  made, their intervals overlapping, the earliest lower bound taken for now
  and the latest upper bound for the start. The users Worker's clock and the
  box's own clock never erase anything: a Worker that stamps time early or a
  box whose clock jumps only makes it wait. No answer erases nothing; the
  space waits.
- What stays, by design, is the minimum the append-only log cannot lose:
  the account's key and names (so nobody else can take the username and
  pose as them), its ways' public keys and the dates of its records
  (claims, ways, heartbeats, the close and the expiry, none carrying more
  than the account and its number). The close and expiry add no personal
  data to the log. Boxes keep a note that the space was erased (the
  storage name and the close's place in the log), and the storage Worker
  its tombstones, so a removed root is never served again. Aliases stay
  reserved, off, as the username does.
- Everyone it shared with is told what will go and when, and can keep a
  copy: it becomes theirs and counts against their own limit. A copy gives
  nobody a key they did not have. (Not built yet: today what it shared
  simply goes with it.)
- Contributions to other people's things (commits, comments, shared
  content in others' spaces) stay with those things, under the old
  username.

## Privacy

Other members and backend readers should not be able to put an account, a
box and a place together. Current admins have deliberate access to ownership
for moderation, as specified below; this is an exception to the original
owner-only privacy goal.

- No box's internet address is stored by any Worker, and none is shown to
  anyone outside the fleet. Members' devices, the fleet's boxes and guests
  with a pass learn the addresses boxes sign for themselves, from the boxes
  ([addresses.md](addresses.md)). Cloudflare sees a box's address while it
  is connected, like any network provider; it is never told which boxes
  share a home or hold copies of the same thing.
- A box's region is coarse ("US East"), never a city. A home's name is an
  opaque label.
- Public pages never say which box served them or whose it is.
- "This box is mine" is a record the owner signs, encrypted to the owner's own
  devices. A member sees their boxes and no one else's. Admins see boxes,
  how they are and what is wrong, and can decrypt the separate moderation
  records to identify owners and group their boxes.
- The records are kept by the storage Worker, where anyone can list them.
  Each holds the box's name in the fleet, the owner's name for it and when it
  was added, signed by one of the owner's devices, all of it one length and
  sealed under the account's current key generation. Each sits in a slot with
  a random id, changed only by a key made from the generation and that id, so
  no request about it is signed by a device and nothing ties two slots of one
  owner together. A revoke moves them to the new generation at the next look.
  A record signed by a device that has left counts only if the member's
  device took it while that device was in, and a box taken off stays off
  whatever the Worker lists, until a newer record of the member's puts it
  back.
- Email and photo are private by default and never tied to a box.
- Later, a box will vouch that its owner may join with a ring signature: one
  of the fleet's qualifying boxes vouches, without saying which.
- The public repository and releases hold, per admin box: an opaque name
  (`box-7f3a`), its architecture, drivers, time zone, TPM
  bank and disks by their partitions' random ids, its public keys and its
  sealed secrets. For the fleet: public keys and service addresses. No disk
  serial, network address, email or owner key: the `public-facts` check fails
  on them. Boxes learn their members from the users log (storage.md,
  Placement); storage keys from before it are only in a box's sealed secrets. The
  owner's own name for a box is in their "this box is mine" record, seen only
  by them. Another person's box is in neither (os.md, Other people's boxes).

## Ownership and moderation

Decided with David 2026-12-06.

- Every current admin can find which boxes have the same owner, keep abuse
  history for that account, identify it and ban it.
- Ownership is hidden from stored backend data and from other members. It
  is not hidden from live traffic: Cloudflare already sees each box's home
  through its tunnel and the owner's app on the same home, so hiding the
  app's address when a box is added would not hide ownership from it.
  Nothing anonymises traffic (no Tor).
- When a member adds a box, the owner's device signs an ownership record
  (the box, the account, the device) and seals one copy to each current
  admin's key. The backend keeps only the sealed copies beside the box,
  never which account owns it. They are separate from the owner's own
  sealed "this box is mine" records.
- An admin's app opens its copy and checks the device's signature against
  the names log. A box whose record does not check out is removed. No
  zero-knowledge proof at registration: the check is the admins'.
- Each admin publishes a key for this, signed by one of the admin's devices;
  apps keep only keys of current admins. When the admins change, an admin's
  app re-seals every record to the current admins. Nothing makes a former
  admin forget what was already opened.
- A ban names the account, and the member's boxes leave at once: beside each
  box the control Worker keeps a tag only its own key can make from the box
  and the account, so on each ban it finds the member's boxes without keeping
  who owns which. Stored data alone neither names an owner nor groups one
  owner's boxes. Admins get no file keys from this.
- Moderation evidence distinguishes a box's owner from the member who
  submitted a workload on that box.

## Storage limits

- Usage counts every piece stored, spares included: at 2+1 a 1 GB file uses
  1.5 GB. A member who gives 4 TB can keep about 2.7 TB of files. The account
  page says both.
- Compression counts: what is stored is what is used.
- All stored data attributable to the user counts, including retained
  history, deleted recovery data, catalogs, manifests, encrypted key
  material and other associated metadata, as well as data and parity
  pieces. Logical deletion does not release usage until retention permits
  physical reclamation and cleanup completes. Count shared stored bytes
  once, not once per referencing version. The retention and capacity
  requirements are in storage.md, Retained data accounting and capacity;
  their full enforcement remains to be implemented.
- Boxes do not know whose pieces they hold, so limits are enforced with
  anonymous upload tokens matching each account's limit (as Privacy Pass).
- Going above the limit is for later.

## What is proved

The implemented proofs predate the 2026-12-06 moderation revision. Items 3
and 6 below state revised targets; the new access, ownership and extension
protocols need their own proofs and tests before these claims hold for them.

1. No two accounts hold one name at once, renames included.
2. A name is only a name: the checking function is proved, and nothing
   unchecked reaches a path, a page or a command. A password is only bytes into
   OPAQUE.
3. Only an account's own key changes that account, old messages replayed
   included; but for its role: the owner approves admins, and an admin makes
   an admin a member again or removes an account, never the owner's (a
   banned account keeps its names and has only the restricted download and
   credential-maintenance access described above).
4. Nobody can reach an account's files without one of its passkeys, devices
   or its recovery key: not admins, boxes, the Worker or Cloudflare.
5. After a revoke finishes, nothing a revoked device holds opens a current
   file.
6. Ownership is readable by the owner and current admins only: the backend
   keeps sealed copies, never an account-to-box directory. Live traffic is
   not in scope (Ownership and moderation).
7. No account stores more than its limit.
8. A guest can read and never change anything, but for the issues it
   creates in a Projects project it was added to (into triage, the
   project owner's storage; a target, not yet proved); someone who left an
   organisation cannot open what it writes after they left.
9. No single device silences the others: a removal one way asks leaves every
   other way speaking, and completes only after its wait, by the way that
   asked, unless disputed; a way whose removal is asked adds no way, so it
   never escapes its removal.
10. The "Is this you?" link only delays: a held removal is decided by the
    recovery key alone, and a hold adds, removes and approves nothing.
11. A person is only ever given keys for what their grants and role reach.
12. After a grant is taken back or narrowed, or its person removed, nothing
    written afterwards opens for them, until they are granted again.
13. Nobody raises their own rung, whatever they sign.
14. The last owner is never removed, demoted or let go.
15. A lost recovery key is replaced from a device only by the vouched device
    that asked, for the key it named, a week or more of log time after the
    ask, with that ask standing (not called off, no rotation since)
    (`signin.device_root_waits`); at the boxes such a hand-over is the
    device's own, witnessed by itself and vouched at the link before, and
    the old root then signs nothing they take (`account.old_root_refused`,
    `device_hands_over_spec`).

## Later

- Joining by bringing a box.
- Going above the storage limit.
- The users service signs, with each answer, a head that carries the present
  time. The head it signs now carries the time of the last record, so it
  cannot tell a quiet log from one that is held back from some; a head with
  the present time lets a box or device say how long ago it last heard the
  whole log.

## Built and not yet

Built:

- The rules (`core/accounts/core`): usernames, reserved names, the names log,
  invites, invite requests, admin proposals, cancelling invites, making an
  admin a member again and removing members (never the owner; a removed
  account's names stay held). The existing removal stops all access and
  erases files after a fixed grace; this is the old behavior to replace with
  Bans and download access, not the revised policy. Also built: renames and
  their limits; name
  holds, ways in and their revokes, password guesses.
- Organisation rules: roles, the family and work presets, key epochs,
  ownership passing on.
- Access (`core/accounts/core/src/access.rs`): the ladder, roles as default
  rungs, grants to people and teams on a thing, a service or everything,
  teams, removing and leaving taking every grant at once, key sets per
  service and per thing that needs one, epochs from one counter per record
  that only goes up, a thing's set made only while a grant needs it.
- Organisations' names in the names log (`Found`, the account's kind), their
  keys made from the founding, never chosen.
- Guests' names in the names log (`InviteGuest`, a guest's claim, `Close`;
  the account's kind `Guest`, by its inviter), at the users Worker
  (`invite-guest`, `close`) with no address kept for a guest, guests
  marked in the names table and refused by the mail Worker; guest claims
  paced in the Worker's memory (`limits.rs`, inside the batch that applies
  them). The guests' things ledger (`core/accounts/guests`) at the users
  Worker (`guestbook.rs`, `POST /v1/guests`, `POST /v1/guests/read`): each
  open invite and each grant in a row of its own, gone rows deleted, the
  ledger signed whole by the names key; only an accept waits for room.
- Access records at the users Worker (`core/accounts/worker/src/orgs.rs`,
  `POST /v1/access`, `GET /v1/access/<id>`, `POST /v1/access/mine`):
  checked with the same rules, each change signed with the names log's place
  and time its signer saw; devices check every record whole and keep each
  record's head, so a shorter or different history is refused
  (`core/accounts/client/src/access.rs`).
- Git's edge check (`core/git/box/src/access.rs`): a push counts when its
  signer's account may push that ref, after Git's own rules
  (`commonty_git_core::rules`, empty for now).
- Storage limit arithmetic, spares included, and shared organisations.
- The users Worker (`core/accounts/worker`, `wrangler.toml` for
  `users.commonty.org`), built for Cloudflare: the log of names and ways in,
  holds, the first invite by admin key, the join mailbox,
  OPAQUE passwords with the guess lock, and the outbox of invite and
  new-way emails for the mail side (`core/accounts/NOTES.md`).
- Clients check the whole log (`core/accounts/client`), and take the fleet's
  key only from fleet.json or the admin.
- "This box is mine" (`core/storage/store/src/mine.rs`, the storage Worker's
  `mine-list` and `mine-put`): a member adds a box with `commonty-storage mine
  add`; the app lists their boxes, up or down, renames and removes them
  (removing drains the member's pieces off the box, storage.md, Removing a
  box), and shows what the account stores against its limit
  (app/NOTES.md, Hardware).
- `commonty account first-invite` and `list`. Later invites come from admins'
  devices (`Users::invite`), from the app's Settings, Admin (with the open
  invites and cancelling them, the members list, making admins, making an
  admin a member again and removing members).
- Signing in, in the app: sign-up with an invite and a held name, the
  recovery key shown and two groups of it typed back, a new device approved with a QR or
  typed code, security keys (CTAP2 hmac-secret over USB on Linux and Mac,
  webauthn.dll on Windows) and passkeys (Windows, Android) that unlock with
  the person verified, a password, the recovery key, the reminder, revoking
  a device or way at the users Worker and the boxes, asked again for
  revokes and changes to the ways in, and replacing the recovery key
  (Settings, Account; `rotate-root` at the users Worker). Every device,
  the first of a new member's included, learns the fleet's boxes from the
  storage Worker, signed with its key (storage.md, Placement).
- A test from end to end, headless: the command makes the first invite, the
  first person signs up with it and invites, a device signs up with a held
  name, a second joins by code
  and is approved, others sign in with a security key, a password and the
  recovery key, and a revoke cuts one off (`app/tauri/src/e2e.rs`). And
  getting back in on the real path (`app/tauri/src/e2e_recovery.rs`): a
  forgotten PIN, a cleared TPM, and every device lost, the lost ones removed
  after the week and the key replaced, all files read again.
- Proofs of item 4 (key wrapping: only an account's ways in open its
  files) and the earlier version of 6, for everyone but the users Worker:
  the upload tokens it
  gives follow each account's limit, which is never below what the
  account's boxes give, so it learns how much they give. The proof covers
  public facts, the sealed "this box is mine" records as the storage Worker
  lists them, and limits; not where pieces go: large files keep one data
  piece in the owner's home, named by one of their boxes, and removing a box
  drains the owner's pieces off it, both of which boxes and the repair
  Worker can see. Nor time: a member's records are written from their
  device's address, and all sealed again together after a revoke
  (proofs/model/README.md).
- Closing an account (Closing an account): the three records and their
  rules (`closing.rs`), the users Worker's expiry and what it erases, the
  closed and erased notices (mail Worker `account-closed`,
  `account-erased`), the boxes' erasure by signed time (storage's
  `closed.rs`, `time_evidence.rs`), and the app's Close account, closed
  screen and Download everything. Tested in the rules, at the users Worker
  (`only_the_recovery_key_closes...`, `after_ninety_days...`,
  `an_early_expiry_breaks_the_log`), on the boxes (`closed.rs`) and end to
  end (`app/tauri/src/e2e_close.rs`). Not proved in Lean.
- Proofs of items 1, 2, 3, 7 and 8, and of the sign-in rules: a held name is
  never taken by another while held and no hold outlives 30 minutes, a key
  speaks for one account, a revoked way never speaks again, the invite's key
  is silent after sign-up, a revoke always succeeds, every added key
  co-signed, no guess while locked; the owner is the fleet's key until the
  first account and that account from then on, at most one first invite is
  open and none outlives the first account (`proofs/model/README.md`).

Not yet:

- The 2026-12-06 ban/export policy, admin deadline extensions, encrypted
  moderation ownership records and their verified private registration.
- Scanning the QR code with a phone's camera: the code is shown as a QR code
  and typed; the Android app is not built (app.md).
- Security keys and passkeys on real hardware: compile-checked for Linux,
  Windows and Android, tested with a stand-in key only; Mac compiles on
  GitHub's runners only.
- Asking again before deleting for good and before sharing with someone new:
  with those features.
- The mail side that sends the invite and new-way emails (email.md).
- Account fields: display name, photo, email.
- Closing an account: told to those it shared with, and their copies;
  the control Worker's records of its game servers' placements and quota
  counts; the Git box's kept access records (`<state>/kept/`).
- Organisations in the app: on since 2026-12-07 (`ORGANISATIONS` in
  app/tauri/src/org.rs; the users Worker's access, content and /v1/mls
  routes, `orgs::ROUTES`, `mls::ROUTES`), once boxes stopped learning who
  reads or writes shared content (shared-content.md, Who reads and writes)
  and its completion checks passed. The key ring (`core/accounts/keys`) is
  built and tested end to end: keys by record epoch and generation, a
  revoked device or a removed account cut off from the next key, a Worker
  that reorders, withholds or holds junk waited out or read past, a device
  too far behind added again. Sharing and revokes use the same confirmation
  path: the device PIN where the key store requires it, Windows Hello, Mac
  LocalAuthentication or Android's presence prompt. Linux's keyring fallback
  has no fresh presence check; real hardware still needs exercising, as
  described above. Older data is no longer re-encrypted when a set moves
  on (storage.md, Key hierarchy); `shared_maintenance` names the new reader
  key, and re-encrypts only a space that asked for it.
- The users Worker's MLS memory (worker/src/mls.rs, 2026-12-05): bytes are
  counted per way in each group and per account across groups, for the
  account that posted, until they leave the window, and posts an hour per
  way and per account. Under one hard ceiling for everything (48 MiB, well
  inside a Durable Object's 128 MB), ordinary bundles stop 12 MiB short; a
  small bundle without a Welcome (a commit that removes a leaf is one: a few
  KiB) is never refused while its way and account are within their small
  budgets (2 MiB a way, 4 MiB an account): past the ceiling it makes room by
  evicting the oldest entries of the accounts using the most, never a
  group's newest 64 or its newest Welcome, planned before anything changes.
  The budgets are sized so an honest remover is never crowded out: a
  device's own small commits are a few KiB each, hundreds before its budget
  ends, and others' use never counts against them; eviction only ever takes
  from the heaviest users. A post is refused only when nothing but groups'
  newest entries is left to evict. A device that reads past an evicted entry asks to
  be added again only when the next commit shows it missed a real one.
- Git's edge check for repositories in a person's space that carry their
  access record beside the tips (devices put it there from `access/` in the
  repository's folder; the box checks it against the names log, counts each
  tip only if its signer may push that ref and takes the repository's own
  record only from those who manage it; of two histories it takes the one
  that goes on further, the one the users Worker serves, and serves nothing
  while they are of one length): the app does not write that folder yet.
  An organisation's things live in shared-content namespaces
  (shared-content.md).
- Renaming an organisation.
- Upload tokens, which bound what each member stores; boxes serve every
  current member of the users log meanwhile, with no limit (storage.md).
- Who may say a box is theirs: any member's device may add any box of the
  fleet to its account. Nothing proves a new slot at the storage Worker is a
  member's: that needs a proof of membership that does not say which
  account, an anonymous token per account (the upload tokens) or a ring
  signature over the accounts' devices, and either signed by a device or
  sent with an account it would say whose the record is. Meanwhile new
  slots are rationed per sender only (16 a day from one IPv4 address or
  IPv6 /56, the place the rest of storage counts as one, so rotating /64s
  gains nothing; spent only on a slot taken; counted in the object's memory
  only, never written, so an eviction starts the day again), with no count of everyone
  together that one sender could use up. There are at most four slots per
  box and 64 more. A slot is proven once written again a day or more after
  it was made (members' devices write each of theirs again daily); with
  all taken, a new slot takes the place of the oldest fresh one, and a
  proven slot is never pushed out for a new one. Slots from before expiry
  count as written when it came in. The risk left: many addresses can
  churn the fresh slots, so a member's new record may be pushed out (their
  device writes it again) or refused while every slot is proven, but they
  cannot touch proven records. The fix is the proof of membership above,
  with the upload tokens. This was weighed at review (2026-12-04) and
  accepted: a count of new slots in all, the other limit tried, let one
  sender lock every member out, which is worse than churn among fresh
  slots; proven records, which members rely on, are out of reach either
  way, and a device writes a pushed-out record again from its own copy. A slot never written again
  goes after a week, any slot after a month unwritten. The fleet's owner
  clears those made since a time (`commonty-storage fleet mine-clear`).
  Each device keeps its own copy of the account's records and writes one
  that goes, or comes back older, into a new slot: a device that left, or
  a clear, removes nothing for good. A device that left keeps its
  generation's slot keys until the records are sealed under the next, and
  may delete or take those slots meanwhile; the records move to new slots. Until upload tokens, the
  limit a member's boxes give is counted on their device and enforced
  nowhere. The admin's enrolment does not write the record: it holds no
  owner's key; the owner adds the box from a device.
- A storage limit granted beyond what an account's boxes give: none is kept
  anywhere yet, so the limit shown is what the boxes give.
- Redirects from old names; the names stay reserved already.
- Item 5 is proved for storage's keys only (`proofs/model/README.md`,
  Revoke).
- Joining by bringing a box, and going above the limit: later.

## Handoff: users log copies and checkpoints (2026-12-14)

Accounts review gaps 2 and 4 (and R9), by the users-log agent.

- Merged: #259 (signed heads, copies on devices and boxes, R9, boxes
  serving the public log, recovery through the boxes). The users Worker is
  deployed from 083e2383; its heads verify against `usersNamesKey`. #267
  (side file without serde's derive) lands in the dependency chain (#269).
- Open: #260 (checkpoints, storage.md Checkpoints, Lean
  `Storage/Checkpoint.lean`) and #266 (adding a device through the boxes).
  Rebase each onto main after #269, then merge. Deploy the storage Worker
  (`workers/storage/worker.js`, CTYACCT2 reader) after #260, keeping every
  binding.
- Release order: box OS release (boxes take CTYACCT2, serve the log, keep
  join parts), then the app. The app writes no checkpoint until every box
  says yes in its free-space answer, and names the boxes that do not.
- Still open:
  - Clearing a fork once the admins have looked: nothing resets a device's
    or box's proof yet (the side file, the keeper's `forked`).
  - A device decides on a log at most a day old. In a Cloudflare outage
    longer than a day, recovery through the boxes waits for a newer signed
    head, which only the Worker can sign.
  - The acct-recovery agent's device hand-over (AskRoot) rebases on #260
    and gates on the client's `root_anchor`.

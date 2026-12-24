# Live change feed and phone push

Decided by David on 2026-12-10, before more services lean on polling:

- F1: a live change feed over iroh. A device holds one connection to a
  nearby box; the box sends a tiny signal when it stores a change in a
  space the device follows; the device fetches only what changed.
  Cloudflare only wakes a device no box can reach.
- F2: phone push the normal way: FCM on Android, APNs on iPhone later,
  carrying an empty wake-up ping. The app fetches and decrypts the real
  notification itself (as Signal does). UnifiedPush maybe later.

Both sit on the transport (transport.md) and on the read gate storage
already has (storage.md, Key hierarchy; shared-content.md). Nothing here
grants anything new.

## What a signal is

- A space is what storage.md calls one: an account's personal storage
  (`o/<owner>/`) or one shared-content namespace (`s/<record>/<service>/
  <thing>/`). Its feed id is `BLAKE3-derive_key("commonty feed space v1",
  prefix)`, 32 bytes.
- A signal is `(space, seq, topic)`. `seq` counts that box's changes in
  that space since the box started (its run, a random 64-bit number said
  with it): a device keeps a cursor per box and run. `topic` says which
  service should look: files (the catalog marks, `index/`), mail (`mail/`),
  git (`git/`, `repos/`), ci (`ci/`), shared (a namespace's heads), account
  (the chain), notice (a controller event for the owner). Pieces and stripe
  records make no signal: they always come before the index entry that
  names them.
- A box keeps the last 256 signals of each space in memory, nothing on
  disk. A device that follows again with a cursor the box still has gets
  what it missed; an older cursor, another run or another box gets `gap`,
  and the device does one change-aware sync of that space (app.md: one
  list of the marks, only moved catalogs read).
- Who can read one: signals travel only on iroh connections whose other
  end proved its key and was let in by the gate below, or sealed to one
  device's X25519 key (the `seal` key its account link names) when they go
  through Cloudflare. Relays, Cloudflare and Google see neither the space
  nor the sequence.

## Following

- ALPN `commonty/feed/1`. A device opens one connection to one box and one
  long stream on it. It sends `follow`: the spaces it wants with its cursor
  for each, the box it is for, the time, a nonce, its seal key and, on a
  phone, its push handle; signed by the device key, and the key must be the
  one the connection proved.
- The box checks each space as it checks a read (`Op::Get`, Purpose
  ReadExisting): a personal space only for a device the newest account
  link lists, a shared namespace only by the shared gate's Read rule. A
  space it refuses is answered `refused` and never sent; the rest are
  answered `followed` with the box's run and seq, then what was missed.
- The box looks again before every signal it sends (in memory: the signers
  it already keeps; for a shared namespace the users Worker's word as reads
  take it, at most GATE_FOR seconds old, asked afresh when it names another
  reader key, at most once a namespace in GATE_FOR), on every newer account
  chain it stores, and every two seconds from what it keeps.
- A connection may send at most 10 follows a minute, each of at most 64
  spaces, checked one at a time; past that it is closed. A device it no longer lets read
  a space is sent nothing more for it; a device no longer in its account is
  closed (403) and loses its push registration.
- Which box: the nearest of the signed boxes list (the app's `Net` already
  measures them), all boxes serving every member's personal space and
  every namespace. One connection carries every space the device follows.
  When it drops, the next nearest is tried (1 s, doubling to 30 s), and on
  a new network all of them again.
- A silent box (cable out, no power: packets dropped, nothing refused)
  closes nothing. The connection's keep-alive brings a datagram every 5 s,
  so a box not heard for 6.5 s is silent: the device follows the next one
  at once, between 1.5 and 6.5 s after the box went, and does not dial the
  silent one again while there is another. Nothing more is sent to know it,
  directly or through a relay.
- Steady state: no polling. The connection's QUIC keepalive is the only
  traffic while nothing changes. The app keeps a safety resync every hour
  (`sync::SAFETY_EVERY`), at once on a new network, and one catch-up after
  each `gap`.

## Between boxes

- A change stored on box X reaches devices that follow box Z through a box
  to box signal on the same ALPN. A box with followers of a space tells the
  fleet's other boxes it is interested (`interest`, the space ids only);
  X sends `origin` (space prefix, topic, change id) to the boxes interested
  in that space, nobody else, and Z, which must itself serve that space,
  makes a signal of its own. A box never passes on what another sent it, so
  nothing loops; a change written to several boxes is one signal (the
  change id, a hash of the name and body, is kept a minute).
- A box takes nothing from another on its word: `origin` only makes Z tell
  its own followers to look, and they read from storage as always.
- Other programs on a box (mail, git, CI, the control agent) tell the
  storage box of their changes on a local socket (`/run/commonty-feed/
  sock`, owner-only). The storage box's own puts go straight to the feed.
- Signed records ride the same connections (compute.md, Networking): a
  `Records` frame goes device to box, box to device and box to box, and a
  datagram on the local socket that starts with `{` is one record. The feed
  never looks inside one; the box's `Carry` (the private networks' keeper)
  checks each, keeps the newer ones, passes them to every linked box, and
  tells each follower only what it may have. A box with records links to
  the other boxes even with no follower.
- Records come in any order (a box's own takes run side by side, and pass
  on what each kept as it goes), and a record can need another the box has
  not taken yet: an account chain the signed head that counts its account,
  an invite list its server's placement. The keeper holds such a record for
  its sender, checked as far as it can be and never checked again: only a
  chain valid by its own keys or a list its signer speaks for; 32 and 256
  KiB per sender, 4 copies per account or server, 512 and 4 MiB in all; a
  sender pushes out only its own, and each runs out after an hour. It is
  looked at again only when a batch keeps what it waits for (a head or log
  page, a placement), by what it waits for. What it cannot hold (a log
  page past what it has, or no room), the box asks for again: `Again` to
  the box that sent it, or to every linked box when a device or the box's
  own program sent it, each within its own wait, kept by the box's key: 5 s,
  doubling while asking brings nothing new up to an hour, back to 5 s only
  when that box's own records after asking kept something. A box answers
  `Again` with every record it holds, in order, at most once in 5 s per
  link. A box that closes its link within 10 s of being first asked is an
  older release that does not know `Again`: it is not asked for a day
  (network-vm, 2026-12-22).

## Away and push

- A device that drops its connection is kept as parked on the box it last
  followed, with what it followed, its seal key and push handle (on the
  box's own disk, `feed-parked`, never in a space). It is dropped when it
  follows any box again (boxes say who follows them in `interest`), when
  its account drops it, or after 30 days (an hour for a device with no push
  handle, woken at most every five minutes).
- A change to a space a parked device followed is a wake for it: at most
  one a device every 30 seconds, and none while it follows any box.
- Wakes go to the storage Worker in batches: one signed request a box at
  most every 2 seconds (`POST /feed/wake`), each item a device's opaque
  handle and the signal sealed to that device's seal key.
- The Worker, for each item: a push handle becomes one FCM send with an
  empty data message (collapse key, high priority, no text), or with a
  note only that note sealed to the phone's notify key (Notify-only key,
  above); a device that
  has the fallback socket open gets the sealed signal on it. Rate-limited
  per handle (one in 30 s) and per box (600 an hour).
- The fallback socket: a device that reaches no box for 30 seconds keeps a
  hibernating WebSocket at the configured storage Worker (never an address
  a catalog names, TLS only): `GET /feed/challenge` gives a challenge good
  for a minute (a MAC, nothing stored), and the device signs the Worker's
  origin, its key and the challenge (`/feed/socket`); the object takes each
  challenge's time once. It syncs through the Cloudflare relay when a
  sealed signal comes.

## Push handles

- FCM is sent by the storage Worker: it already checks every box's signed
  request against the boxes list, and its JavaScript signs the OAuth token
  (RS256, WebCrypto) without a new dependency. The service account is its
  secret `FCM_SERVICE_ACCOUNT`; boxes never hold Google credentials, and
  nothing about pushes is stored in the Worker.
- A phone gets its FCM token, sends it signed to the Worker
  (`POST /feed/handle`, its account chain beside it as for the relay),
  and gets back its handle: the token sealed under a key the Worker derives
  from its secret (AES-256-GCM, the device key in the associated data). The
  handle goes in the device's `follow`, and so is kept per device by the
  box it parks on. The Worker unseals a handle only to send, and a handle
  shown for another device does not open.
- A revoked device: every box drops its parked entry and handle as soon as
  it stores the newer chain, and the Worker checks the handle's device
  against the newest chain it holds before sending. A new secret makes
  every handle useless; phones get a new one at their next unlock.

## Waking up

- The ping is empty, the same one byte every time: Google learns only that
  this phone was woken.
- Unlocked (the app in the background, within its idle window): the app
  follows again, fetches what changed, decrypts it and shows the real
  notification (who wrote, which repository, which job).
- Locked: the device key needs the person (app.md), so nothing behind it
  can be opened. A phone says what its notify-only key opens (below):
  "New mail from Ann" and the subject, "Ann added 3 photos to Family".
  Without a preview, or with that service's previews off, it shows the
  topic alone ("New mail", "Something new").

## Notify-only key

Decided by David on 2026-12-10: a phone keeps a separate notify-only key,
so a locked app can say what changed, accepting that anyone who unlocks the
phone itself can read those previews.

- The key. A P-256 key of the phone's own, made by the unlocked app for the
  device key it has (a new device key, a new notify key). Its secret, and
  the preview keys below, are kept in a file sealed under an Android
  keystore key that needs no person (`Notify.kt`); the device key, the
  account's keys and every space's keys stay behind the person as before.
  It is vouched for by the device key: the phone gives it only in requests
  its device key signs (the storage Worker's `/feed/handle`, the mail
  service's `push`), and each takes it only from a device the account's
  newest chain lists.
- What it opens: previews, and nothing else. One seal for all (`core/feed`'s
  notify.rs, the Workers' `sealNotify`, `Notify.kt`): an ephemeral P-256
  key, ECDH, HKDF-SHA256 over both public keys and a label, AES-256-GCM
  under that once-used key. The labels: `mail` (the mail service to a
  notify key), `preview` (a member's app to a space's preview key), `wake`
  (the storage Worker to a notify key). A seal made for one never opens as
  another.
- Mail. The mail service reads a message from outside as it arrives (it
  is the address mail is sent to). When the sender checks passed DMARC it
  seals `{who, subject}` to each listed device's notify key, `who` the
  checked From address (a display name proves nothing: "Your Bank" is
  anyone's), after the push message's usual four bytes, and keeps nothing
  of it. Mail whose checks did not pass, and a member's sealed mail, which
  it cannot read, are "New mail" alone.
- Shared spaces. A space's preview key is made one way from its current
  reader key (`BLAKE3-derive_key("commonty notify preview v1", reader seed,
  prefix)`, reduced to a P-256 scalar). Every reader and writer has the
  reader key; the key moves with the space's epoch, so a member taken out
  opens no newer preview. A member's app adding photos to an album signs
  `{count}` with its note key (P-256 ECDSA, the key made from the device
  key's signature of a fixed message, so the same every time) and seals the
  signed note to the preview key, with the key's 8-byte id in front. The
  note key's public half is a file of the album (`note-keys/<id>`), signed
  in as the author's like every file, so a reader learns whose it is from
  the album's checked record when it reads the album unlocked, and keeps
  that name and the album's own name with the preview key. A note names
  nobody: the phone names the key that signed it, "Someone" for a key the
  album does not name, and says nothing for a note that does not verify.
  The app stores the note as `notes/<hash>` on every box of the album with its
  write ticket, before the change itself. A box takes a note of at most 768
  bytes and makes no signal of it: it wakes each phone parked on it that
  follows the space and may read it now, the note in the wake. The storage
  Worker seals the note once more to the notify key in that phone's handle
  and sends it as FCM data `n`; Google and the Worker see ciphertext only.
  The change after it wakes nobody twice (one wake a device in 30 seconds).
- On the phone: the FCM service, the app locked, opens `n` with the notify
  key, finds the preview key by id, opens the note, and says its words; the
  mail push the same with the notify key alone. Notify keys that are not
  points of P-256 are refused when given; a wake that fails to seal or send
  fails that item alone. A preview older than two
  days is not said. The words are private on the lock screen when the
  person asked Android to hide what notifications say there; their public
  version is the topic.
- Settings, This device, Lock screen: Mail previews and Photos previews,
  each on or off (on unless turned off; per phone). Off, that service's
  preview keys leave the store and Mail is left without the notify key, so
  the phone cannot open them and says the topic.
- Unlocked, nothing changes: the app follows again and shows the real
  notification from what it fetched.
- Revoked: the device leaves its account's chain, so the Workers send it no
  preview (the storage Worker checks the handle's device against the
  newest chain, the mail service the names table), boxes drop its parked
  entry, the revoke's new epoch gives every space a new preview key, and
  the app forgets the store when it finds itself removed.
- Lean (`proofs/model/Transport/Notify.lean`): from the notify store and any
  ciphertexts, only notify and preview keys can be had, so no storage
  ciphertext opens; a preview goes only to a device the account lists when
  it is sent, and a revoked device gets none after; a preview made after a
  revoke is under a key the revoked phone's store never holds.
- Tests: the seal across Rust, JavaScript and Kotlin (`notify-fixture.json`,
  the Workers' tests, the emulator); the hub's note wake (`core/feed`'s
  `a_preview_rides_the_wake_of_a_phone_that_reads_the_album`); the emulator
  walk with the app locked says "New mail from shop@example.net" with "Your
  order" from the mail Worker's real push of an ARC-sealed message that
  passed DMARC, "Ann added 3 photos to Family" from a note the app signed
  and sealed and the storage Worker's seal around it, and "Someone added 3
  photos to Family" for a note signed by a key the album does not name.

## Budget

Per change, while boxes are reachable: zero Cloudflare requests (signals
go box to device and box to box). Cloudflare is used for:

```
feed: wakes for parked devices   batched a box every 2 s   1 Worker + <=1 DO request a batch
feed: push handle                 one a phone an unlock     1 Worker request
feed: fallback socket             only with no box          hibernating; 1/20 a message in
```

`workers/budget` models them (budget.mjs `feed` rows); the test stays green
at 100 members and 40 boxes.

## What it must show

- A change on one device on another's screen in under a second on one
  network and under two across homes (the test measures the signal and the
  sync behind it).
- A device that does not follow a space gets nothing of it, and a device
  that may not read it is refused.
- A revoked device gets no further signal and no push, at once.
- Zero Cloudflare requests per change while boxes are reachable (counted).
- A wake reaching an Android emulator.
- Lean (`proofs/model/Feed`): a device learns signals only for spaces it
  can read; revocation stops signals.

## Open

- APNs: with the iPhone app.
- Previews from Files, Git and CI: their senders do not seal notes yet, so
  a locked phone says their topic.

## Setting up FCM (David)

Account creation is David's. Once, in a browser:

1. console.firebase.google.com, Add project, name it `commonty`, Google
   Analytics off.
2. In the project, Add app, Android, package name `org.commonty.app`,
   nickname Commonty; skip the SDK steps. In Project settings, General,
   note the project ID, the app's App ID (`1:...:android:...`), the Web API
   key and, under Cloud Messaging, the Sender ID. None of these is secret;
   they go in the app's build.
3. console.cloud.google.com, the same project, APIs and services: make sure
   "Firebase Cloud Messaging API" (V1) is enabled.
4. IAM and admin, Service accounts, Create service account `commonty-push`,
   role "Firebase Cloud Messaging API Admin" only. Its Keys tab, Add key,
   JSON: a file downloads.
5. `npx wrangler secret put FCM_SERVICE_ACCOUNT --name <the storage Worker>`
   and paste the file's contents, then delete the file.

## Internal notes

- Built 2026-12-10 on branch `feed-core` (PR #175): `core/feed` (signals,
  `Hub`, `Follower`, `Batcher`, the local socket), the box's `BoxGate`,
  `WorkerWake` and the hook in `PieceServer::answer`
  (`core/storage/net/src/feed.rs`), the mail box telling the socket, the
  app's `feed.rs` (follow after each connect, a sync on each signal, the
  window's `commonty-changed`, the git bell, the fallback socket), the
  storage Worker's `/feed/handle`, `/feed/wake`, `/feed/challenge` and
  `/feed/socket`, the budget rows, `proofs/model/Transport/Feed.lean`.
- Branch `feed-push` (PR #183): FCM on Android (`Fcm.kt`,
  `FeedMessagingService`, `Phone.fcmToken`/`pushWoken`/`pushTestWake`),
  the handle asked of the storage Worker when the FCM token is new
  (`feed::push_handle`, kept in `feed-push.json`), the emulator walk's FCM
  wake while locked, and the app test of a change on one device on another
  by its signal alone (`net.rs`). FCM needs fleet.json `fcm` (projectId, appId,
  apiKey, senderId) from David's Firebase project and the Worker's
  `FCM_SERVICE_ACCOUNT` (Setting up FCM, above).
- Handoff, 2026-12-10, after #174, #175 and #183 merged. Left to do, in
  this order:
  1. DONE 2026-12-10: the storage Worker deployed from main at 48c7291
     (`commonty-os-storage`, both files uploaded twice, every binding kept
     with `keep_bindings`; no `FCM_SERVICE_ACCOUNT`, so FCM stays inert).
     `/feed/challenge` answers at storage.commonty.org; `/feed/handle` and
     `/feed/wake` refuse unsigned requests (403). The brake is unchanged:
     the alerts Worker's `CONTROL` and the controller's `ROUTES` are the
     same KV namespace, the controller's five-minute cron reads `slow`
     (absent: not slow).
  2. DONE (branch `feed-shared`): the app follows every namespace its
     account reads. `shared_maintenance` lists them once (albums,
     organisation libraries, repositories) and gives the feed each one's
     reader key made from the ring (`content::current_reader`, nothing
     asked); opening a namespace gives it the key the Worker names
     (`Feed::set_reader`). A space a box refused is followed again at the
     next look. A Shared signal reads that album again into Photos' cache
     (`shared_album_changed`) and tells the window that service's screens;
     the account's own sync runs only for its own topics. Test: a member
     taken out of an album hears nothing more once the key moves (GATE_FOR
     at most), is refused with the old reader key, and a reader still in
     follows with the new one (accounts keys test
     `a_removed_member_follows_an_album_no_more...`, real users Worker
     logic and shared gate).
  3. DONE (branch `feed-control`): the control agent tells the feed
     (`core/control/agent/src/feed.rs`). Each job report also sends
     `o/<space>/ci/<job>/<state>` (the state in the name: running then
     failed within a second are two signals), private jobs to the owner's
     space, public ones to the submitter's. Owner events: each owner
     refresh (the controller's `owner-v2` hint, else hourly) gives the box's
     state for its owner (`box-active`, `box-paused`, `box-left`), kept in
     `owner-state.json`; a change sends `o/<space>/notice/<state>-<at>`
     (a fresh box with no state was in no one's fleet, so its first joined
     look is a change). The controller never says whose a box is: the
     owner's space comes from the ownership record the app already signs at
     joining (by code, ticket or pin). The app seals that record, with the
     account's storage space signed by the same device, to the box's own
     key (its Ed25519 key's X25519 form; `boxowner::ToBox`), and the
     controller keeps the sealed copy beside the admins' copies and hands it
     back in `pair-status` with the digest of the record the box joined
     under. The box takes the space only when the copy opens with its key,
     is about this box, matches that digest and both signatures are the
     device's (`feed::sealed_space`), and keeps it as `owner-space.json`
     with the owner key it came under. A box that joined before the copy
     gets one when the app that added it next unlocks
     (`seal_to_old_boxes`): `box-status` gives the log position its record
     names, the device signs that record again (Ed25519 signs alike, so the
     digest is the controller's) and sends it with the copy as an owner
     request, `box-seal`, taken only for that digest and only once. Until
     then the space comes from private jobs, as before; a box that left
     tells only the owner it was under. Test:
     `a_fresh_box_tells_its_first_owner_event_to_the_space_sealed_to_it_with_no_job`
     (agent) and `a_fresh_box_learns_its_owners_space_from_the_copy_sealed_to_it_at_joining`
     (controller, through `pair-claim` and `pair-status`).
     The agent's unit has the `commonty-storage` group for the socket.
  4. DONE (branch `feed-nat`): measured across two NATs in
     `transport-nat` (2026-12-10, laptop lane). box2, behind one NAT, runs
     the feed as the storage box does (`BoxGate`, the piece server's
     hook); on box1, behind the other, `commonty-nat feed` follows the
     owner's space as the owner's device and writes ten index entries,
     UDP between the homes blocked so the box relay carries everything.
     Each write's start to its signal: median 9 ms, worst 10 ms (path
     relayed through https://20.0.0.1:8443, no Cloudflare frame). The VMs
     share one host, so a real pair of homes adds its round trips to the
     relay; the test fails above 2 s. The test's relay admits the owner's
     device as the relay box admits a member's device by its chain.
- Shipped 2026-12-10: box OS release 0.30 (from e1b136a, signed with the
  spare key, first wave home1, home2, home3) carries the control agent's
  feed tells. Still to ship: an app release with the shared-space
  following (#188). Its Android APK needs main's android build fixed
  first: #193 put photos-render's font in the app's Nix sources, and
  android-clippy then stops on seven desktop-only Photos/Movies functions
  unused on Android (`photos_original`, `shared_original`, `extension`,
  `movies_import_picked`, `walk`, `photos_import_picked`,
  `photos_backup_add`). The app walk's `PhotosFirstPaint` (< 100 ms)
  failed on ubuntu CI for #188 (117 ms) and for git-cold-open (223 ms),
  neither touching Photos: a timing flake to root-cause.
- Found by the app's end-to-end test (2026-12-10) and fixed: a device
  never took its old catalog marks off the boxes (it listed
  `index/<device>.`, which a box refuses: only whole folders are listed),
  and a reader with two marks for one device kept whichever came last, so
  a change could be skipped for good; a sync also tells twice, and the
  second tell's list predates the first's mark. Old marks now go by the
  `index/` list already read and the mark told earlier, and a device with
  more than one mark is read.
- Built 2026-12-10 on branch `notify-key`: the notify-only key (above).
  `core/feed/src/notify.rs` (the seal, preview keys, `Note`), the hub's
  `notes/` wake, the shared gate taking `notes/<hash>` (at most 768 bytes,
  write ticket), `WorkerWake` sending `note`; the storage Worker's handle
  carrying the notify key and `n` in FCM data; the mail service's `push`
  op taking `notify` and sealing `{who, subject}`; the app's `notify.rs`
  (store kept at each sync and when shared spaces or the setting change,
  forgotten when the device is removed), Photos' `note_readers`, Settings,
  This device, Lock screen; `Notify.kt`, `Push.kt`, `Fcm.kt`; the emulator
  walk's `notify-test` and the preview steps; `Transport/Notify.lean`.
  Boxes take notes from the box OS release after it; until then a phone
  hears the topic for shared spaces (mail previews need only the Worker).

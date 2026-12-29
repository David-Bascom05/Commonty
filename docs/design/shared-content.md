# Shared content

This is the content protocol for the access records in [Accounts](accounts.md),
used by Files and private Git. An access record, service and opaque thing ID
name a namespace. An organisation's namespace belongs to its stable names-log
identity, not its founder's personal storage root. A member leaving does not
move the namespace or require that member's device to remain online.

## Authority and ordering

A current account way signs each head change. The users Worker checks its
current signed names/access state, pending-removal restrictions and operation
policy, then orders the change with compare-and-swap on the previous ciphertext
hash. It signs the accepted namespace, predecessor, sequence, ciphertext hash,
logical manifest commitment, protected-settings commitment, keyset, epoch,
generation and names/access positions. Head reads have a fresh signed nonce;
absence is authenticated too. A cached old head cannot answer a new challenge.
A sequence cannot wrap, a tombstone cannot be resurrected, and changes cannot
move backward in accepted policy positions or a keyset's generation.

Devices independently check the writer's signature and permissions against the
signed names/access prefixes at the accepted positions. The Worker's ordering
signature is not a substitute for that permission check. It is needed to tell
an accepted pre-revocation write from a revoked writer backdating a new one.
This uses Cloudflare's ordering/freshness trust; it is not a claim that a
compromised ordering authority cannot fork history. Persisted observed heads
and signed conflicting receipts are the evidence for such a fork.

Editing requires Write. A revoke never requires re-encryption (storage.md,
Key hierarchy, Revoking); a space may choose to re-encrypt its old data in
the background. Re-encryption also requires Write, and preserves the
logical commitment exactly. A reader cannot publish a purported re-encryption:
unchanged plaintext hashes alone do not prove the ciphertext opens, and would
otherwise give a reader availability control. Export-only accounts retain
reads and credential/MLS maintenance; remaining authorized writers rewrite
content. Permanent namespace deletion requires Owner. Owner succession and
account recovery remain the access protocol's operations; losing the last
working writer does not grant a reader mutation authority.

For private Git, the protected commitment covers the canonical repository
metadata files. After creation, changing it requires Manage. Its last accepted
settings change retains a separate signed authorization and ordering receipt,
so a later Write-only content commit cannot impersonate a settings change.
Clients recompute both commitments after decrypting. Invalid ciphertext or a
mismatched commitment is rejected, not interpreted as an empty repository.

## Encryption and storage

Each encrypted manifest has a random salt, canonical filenames and metadata,
and keyed content identifiers. The logical commitment includes that salt, so
the public digest is not a plaintext filename/content dictionary. Placement
and ciphertext identifiers are outside the logical commitment: re-encryption
can change them while preserving the exact logical manifest.

Keys follow storage's key hierarchy (storage.md, Key hierarchy):

- The space key of an epoch comes from the current checked MLS exporter
  ("commonty space key"), scoped again to the namespace, keyset, epoch and
  generation. Each new epoch's key seals the one before ("commonty epoch
  v1", the namespace, both epochs), and that seal rides in the manifest, so
  a member given the newest key reads every older one, and a removed member
  never reads a newer one.
- Each file has a random key and each chunk a random key. A file's entry
  holds its chunk list (keys, sizes, keyed plaintext hashes) sealed under
  the file key, the file key wrapped under the epoch key ("commonty wrap
  v1", namespace, epoch, file, purpose), the key commitment
  (`BLAKE3-derive_key("commonty file key commit", file_key)`), and the
  writer's Ed25519 signature over all of it with the access position it
  was written at. A device takes an entry only when that way had Write
  there, and a chunk only when its plaintext matches the entry's hash.
- Entries written before file keys (sealed under the epoch's exporter key
  directly) keep opening with that key from the key archive. New entries
  use file keys; nothing old is rewritten for it.
- A writer reads a fresh challenged head and the newest epoch before
  sealing; a device refuses a head or an epoch older than one it had seen as
  it asked. Of two readings at once the late one takes the newer head
  (`core/accounts/keys/tests/crossing.rs`).
- Dedup is inside the namespace only: by the keyed fingerprint in the
  sealed manifest. Stored pieces are named by their ciphertext's hash.

Content is chunked, compressed, padded and authenticated using the existing
storage crypto. Each sealed chunk
has two data pieces and one parity piece on three independently identified
disks. Two pieces reconstruct it. Piece digests and the encrypted manifest's
accepted digest are checked before use. Encrypted manifests have replicated
copies; an accepted content head is published after the needed blobs are
stored. A failed compare-and-swap leaves unreferenced ciphertext, not a partial
accepted update. Such ciphertext belongs to the cleanup/repair accounting.

Storage boxes accept shared paths separately from personal root ownership,
and do not learn who reads or writes them (Who reads and writes, below).
Plaintext filenames, Git packs and encryption keys never go to boxes.
Authorization to use shared storage is never evidence that the requester owns
the serving box. The private account-to-owned-box/place mapping is a
different protocol in Accounts. Relays must not append origin-IP or private
home-location hints to requests.

Namespace discovery is an authenticated, bounded page of opaque IDs for a
service-wide reader. A narrower reader gets IDs from the checked grant keysets
and learns no directory of other namespaces. Content heads and index pages are
loaded lazily; the Worker does not load every manifest or content head at cold
start. Boxes store the ciphertext, not the Worker.

## Who reads and writes

Decided with Photos (photos.md, Prerequisite): a box serving a shared
namespace does not learn which account or device reads or writes it. The
rules, reviewed as a whole on 2026-12-07:

1. A box sees, of a shared request, only the key that signed it, the
   namespace, the operation and, for a write, a ticket. Its answer depends on
   nothing else.
2. Reads are signed with the namespace's reader key: an Ed25519 key whose seed
   is derived from the current content key (the MLS exporter key of the
   namespace's key set, epoch and generation, scoped to the namespace). All
   holders of that key sign as one reader.
3. Only a current writer names a reader key at the users Worker
   (`content/reader`): signed by its way and by the reader key itself (so it
   holds the private half), at the key set's current epoch, at a generation
   no earlier than the one held and never past the key set's MLS log, with
   the ways in its MLS group for that key set (everyone holding the key the
   reader key is made from; it is one of them; a group with any leaf that is
   not a way's names no reader at all). The Worker takes it only
   while every one of those ways is a member now: a listed way of an account
   in the names log that reaches the thing with Read.
4. A box asks the Worker for the namespace's gate (`content/gate`), with a
   fresh challenge and nothing about the requester, and keeps the answer 10
   seconds. The gate names the reader key only while it is of the current
   epoch and every way of its group is still a member. A way removed (or its
   account removed, or no longer reaching the thing) hides it at once, and
   rule 3 refuses that generation's key again, since the removed way holds
   it: removal forces a new generation before any read. The remaining
   writers' devices sync, which commits the way's removal in MLS and starts
   the next generation, and name its reader when they next open the
   namespace; until then the namespace reads nowhere. Account policy over
   time (a ban's download window) does not change MLS membership and is not
   part of this rule.
5. The gate also carries a digest of who may write and who may delete now:
   every way of every current account with Write (Owner, for deleting) at the
   thing under account policy. It is keyed with a secret of the Worker, so a
   box that knows every way in the fleet cannot test who is behind it.
6. Writes carry a ticket (`content/ticket`). The device asks with its way,
   naming a one-off key and the box; the Worker checks Write (Owner for a
   delete ticket), account policy and that the namespace is not deleted, and
   signs a ticket naming the namespace, key set epoch, the writers digest,
   the one-off key, the box and an expiry ten minutes on, and no account or
   way. The box takes it once, only from that key, and takes writes from that
   key while it is unexpired and its epoch and writers digest are the gate's
   (a ticket newer than the box's remembered gate makes it ask again).
7. So a removed account, a removed way and a lowered rung lose reads (rule
   4) and writes (rule 6) together, at every box within the 10 seconds a box
   keeps a gate. A rung lowered without losing Read keeps the keys and loses
   only writes.
8. Album references (David, 2026-12-09). An album points at photos where
   they are, in the personal space of whoever added them. Each writer names
   at the users Worker the objects of their own space the album references
   (`content/refs`: signed by its way, Write at the album now; the Worker
   files them under that account's storage name, so nobody names another's
   space). The objects are bundles. A box asked for a referenced object's
   pieces or stripe record (`s/<album>/ref/<storage>/<name>`) asks the gate
   with that object, and serves it, read only, to the album's current
   reader key only while the gate says the references name it
   (`content::granted`), and only while the space's own account is a
   member with Write at the album and content writes allowed; nothing else
   of that space. Taking a photo out (the writer names the set without it;
   taking references back needs no Write), a member out (rule 4), or the
   referencing account losing Write or leaving ends the read at every box
   within the 10 seconds it keeps a gate; the gate drops such an account's
   references when it next sees them. Given Write again before that, they
   grant only what it could post again at once. Other chunks
   in a referenced bundle stay sealed under their own keys. Boxes can see
   that the album and the owner's library share objects; that is accepted.
9. Bounds: an account asks for at most 1200 tickets and reader namings an
   hour. A box keeps, per namespace, at most 1024 tickets and registered
   nonces, dropping the soonest to expire, and remembers at most 4096
   namespaces, dropping the least recently used. A dropped nonce lets nobody
   else use its ticket (rule 6 binds it to its key and box); one account's
   tickets push out only tickets of namespaces it writes to.
10. Rows of things never saved: a reader or reference row written for a
   thing with no head is listed for the account that wrote it. An account
   holds at most 32 such rows; saving a thing frees its place. At 32 the
   oldest gives way to the next once it has been held an hour, and before
   that the request is refused with the wait. A row goes 7 days after it was
   made if the thing still has no head (a writer names it again when it next
   opens the thing); a daily sweep removes these, and any such row no list
   holds. An upload's first sweep waits an hour, so a row with no list and no
   age, named by the Worker before it, is at least that old when it goes. A
   saved thing's rows are never removed by either.

What could go wrong at the users Worker's own rows, and the test for each
(`core/accounts/worker/tests/service.rs`, `content_rows`, and
`src/content.rs`):

| Threat | Test |
| --- | --- |
| Rows kept in memory throw out the rows the request being answered needs, so every save is refused until a restart | `a_memory_full_of_reader_rows_blocks_no_ones_save`, `a_requests_rows_stay_and_the_least_lately_asked_go` |
| A request that cannot be served is told to try again for ever | `more_rows_than_fit_is_said_so_never_busy` |
| One member or device stores rows without end for things never saved | `one_member_holds_only_so_many_rows_of_things_never_saved` |
| Those rows stay for ever, or clearing them takes a saved thing's rows | `rows_of_things_never_saved_run_out_and_saved_things_keep_theirs` |
| The first sweep takes the row a save in flight has just named | `the_first_sweep_after_a_deploy_leaves_young_rows` |
| A client asks again at once | `the_asks_an_hour_refusal_says_how_long`, `a_full_mailbox_says_how_long_to_wait` |

The object keeps 256 rows in memory between requests, the least lately asked
for going first, and throws none out while a request is being answered.

What it does not hide or prevent:

- Cloudflare's users Worker still learns who, as it does today, and keeps
  the ordered head with the writer's signed request; devices still check the
  writer's signature and permissions (Authority and ordering).
- A box can link everything signed with one reader key (one namespace's
  readers) or one ticket (one write session), and sees sizes, timing and
  network addresses: this is not traffic anonymity, which is later.
- A writer could name a reader key not made from the content key and spoil
  reads, as it could already spoil content. Committing the reader key in the
  MLS log, so devices and boxes check it, is later.
- Anyone who knows a namespace's (random) ID can ask its gate: whether it
  exists, its epoch, and when its writers change.
- An album that points at its owner's photos tells boxes which of the
  owner's objects it shares (rule 8).

The model is `proofs/model/Accounts/WhoHidden.lean`. The tests from end to
end are in `core/accounts/keys/tests/keys.rs`:
`boxes_learn_no_one_and_a_removed_member_reads_nothing_once_the_key_moves`,
`a_revoked_device_loses_reads_and_writes_at_the_boxes_at_once`,
`a_ticket_stops_when_its_writer_loses_write`,
`an_interrupted_reseal_keeps_the_old_head_and_resumes_with_a_disk_down` and
`tickets_are_rationed_per_account`.

## Device persistence and recovery

MLS private state is device-sealed and written durably before publishing a
commit or a key package whose private half it contains. A persistence error
stops publication. The app loads this state only under its unlocked session
and idle/agent authorization guard, and drops it before releasing that guard.

Exporter-key archives contain historical content keys but no old device's MLS
provider/leaf state. They are sealed under a domain-separated personal storage
generation key with account/device binding, and replicated in the account's
personal storage namespace. They are not plaintext Files entries or agent
read results. A new shared write requires two recovery-envelope replicas.
A read can continue when an additional backup cannot be written.

An approved new device or an account restored with its recovery key already
receives the personal generation ring. It can open these archives and merge
nonconflicting historical keys. Import rejects conflicting known keys as a
whole. It grants no current ACL permission and does not restore an old leaf's
identity. The device must join or restart MLS through current membership
checks before writing; a restarted group uses a new generation at the log's
end. The existing root-only recovery waiting/contestation rules still apply.

## With no connection

Files shows a space at once from what this device has
(`app/device/src/shared/waiting.rs`): its list as last read here, and over it
what was saved here and is not sent yet, marked "Not sent yet". Such a file
opens from its sealed queue. The list is read again behind the window, and the
screen is told only of a change. A folder whose boxes do not answer keeps the
files it was last known to have; the users service decides which folders there
are. The list of the person's spaces is kept the same way, and used only while
the users service cannot be reached, so a space opens after a restart too.

What waits is known by its item's id. A file queued with a name alone stands
beside one of the same name, never in its place. When it is sent it becomes a
file of its own if it is another's (`apply_file_edit`).

A save knows the version it was made from: the file's mark (its bytes and
time) as the boxes have it, else as the kept list had it. So one made with no
connection is the file's next version when nobody touched it, and a second
one goes after the first. When its file is there no more, deleted or under
another name, the save is held before anything is written and Files asks where
it goes (`shared/placed.rs`; files.md, Shared spaces). That it is held stands
sealed in `shared/beside`: the queue's own form is unchanged, since app 0.14
refuses one it does not know. That version sends a held save as it always did,
as a file beside.

A file that was renamed and then changed too has neither name nor mark of the
one the save was made from: it is told as deleted.

A sent file that was opened here opens with no connection too
(`shared/opened.rs`). Its text is kept sealed on the device, 64 MB of the
latest, and only as the version the space's list has:

- One that is changed or deleted there, or no longer the person's to read,
  goes from the disk the first time the device hears of it. Every space with
  a file opened here is asked about after an unlock and a sync, not only the
  one on the screen.
- None opens once the users service was not heard about its space for 30
  days. A clock set back does not make that longer.
- A person who was taken out can so read, until their device is online again
  and for 30 days at the most, what they had opened before.

An app that puts a file of its own into a space (a shared chat) uses the same
queue (`shared/items.rs`), as an item of its own:

- `space_item_new` keeps it here and gives back the item's id. A name that is
  there already stays another's; the new file gets a number.
- `space_item_again` goes over what the app put there last, known by the sum of
  its bytes, so another device of the person's can do it too. What somebody
  made of it meanwhile stays, and the new words go beside it, unasked: also
  what the person made of it in Files that waits here or was refused, for only
  what the app itself put into the queue is followed or replaced. A file that
  was renamed is known by the same sum, and keeps its new name.
- `space_people` says who can read what is put there as last known here, and
  asks again behind. It is dropped when the users service says the person is
  not in the space any more.
- `space_item` says whether it waits, what it is called there, or that the
  space refused it. A refused one stays here until the person lets it go in
  Files, or the app writes it again.

"Keep on this device" works on a space's file or folder too (`here.rs`). Its
files come without being opened, new ones in a folder follow, and none of them
goes to make room; every other line above holds for them as well. It is known
by the space and its item, a folder by its name, and followed by its files'
marks when somebody renames it. A file larger than Files opens from a space
(16 MB) is not kept.

App 0.14 passes over what is kept here, and removes none of it.

### Renaming

A file or folder of a space gets another name, and moves within the shared
folder it is in, by its item's id (`shared/names.rs`). What stands at the top
of a space is an item of its own: it is renamed there. Into another shared
folder it goes as into another space (below).

- It shows at once, marked "Not sent yet", with or without a connection, and
  stands sealed on the device (`shared/names`) until the space has it. The
  queue of saves is unchanged, so app 0.14 still sends what is in it.
- What was saved here before a rename is sent before it. A file saved after it
  is saved under the name the space still has, and goes first too.
- A new file saved under the name one was renamed from is a file of its own: it
  goes after the rename (`names_before`).
- A taken name gets a number, when it is asked and when it is sent. Nothing is
  written over. A file that somebody else deleted or renamed meanwhile stays
  as they left it.
- Who may no longer write there is told that the file keeps its name.
- A file stays its author's: what they signed, with the name it had, goes with
  it in the item's list (`renamed`). App 0.14 passes over it; if that version
  then changes the same item, the proof is gone and the file counts as put
  there by who renamed it.
- What this device sent is in the list it keeps before it leaves the queue, and
  a reading that began earlier is not kept over it: no name flickers back.

### From one space to another

Two spaces have different readers and keys, and so have two shared folders of
one space. Nothing is renamed between them: a move is a copy into the other, and once that is there, the original
goes to its item's Trash (`shared/across.rs`).

- Files asks first, and says who can read it there. What is picked gets a place
  of its own at the top of the other space, under a free name. With no
  connection the readers are not known, and Files says that. Within one space
  it goes into the folder the person picks, or to the top, and who reads that
  is said the same way.
- It shows at once: gone from the one, "Not sent yet" in the other, where it
  opens. It stands sealed on the device (`shared/across`), with or without a
  connection. What was saved or renamed here before it goes first.
- Cut off anywhere, the file is in one of the two spaces or in both, never in
  neither. Only who may write in the first space may move out of it.
- A file somebody changed after it was copied stays, and Files says that it is
  in both. One that is gone before it was copied is said too.
- Undo before it went: it never leaves. After: the original comes back from
  Trash, and the copy goes to the other space's.
- Its earlier versions stay with the original. The copy is put there by who
  moved it.
- App 0.14 passes over `shared/across`: a copy that is in the queue is sent,
  and the original stays.

### Trash

What is deleted in a space goes to the Trash of its own item: the file gets the
name `.commonty/trash/<when>/<name>` there (`trash_name`, `space_bin`).
Nothing is deleted for good, by anybody, and nothing empties it.

- It is a rename: at once, with or without a connection, kept sealed, sent
  after what was saved before it. Two files of one name may be in it.
- Whoever may write there may delete and put back, whoever put it there. Who
  may read the item may read what is in its Trash, as before.
- Put back gives it the name it had; a taken one gets a number. A folder goes
  into the one that is there by now.
- A save made offline over a file that is in Trash by now is asked about like
  one whose file is gone. Its delete from this device asks nothing.
- `entries` leaves Trash out, so no list, search or app shows it;
  `every_entry` has it.
- App 0.14 does not know of it: it shows such a file under that name, in a
  folder `.commonty`, and changes it like any other.

| Threat | Met by | Tested |
| --- | --- | --- |
| Someone with the disk reads a space's file names | the list is sealed to the device key, as the queue is | `a_save_with_no_connection_shows_at_once_and_after_a_restart` |
| It is shown while locked | read only in an unlocked sitting | the same |
| A file that waits hides another member's of the same name | matched by the item's id | `what_waits_is_over_its_own_item_only` |
| A member who was taken out still sees the list | the users service's own word takes it from the disk; no answer does not | `the_list_of_a_space_goes_with_the_membership` |
| Someone with the disk reads what was opened of a space | each file and their list are sealed to the device key, under names that say nothing | `a_shared_file_opened_here_opens_with_no_connection` |
| An opened file is shown while locked, or one that never was opened stands here | read only in an unlocked sitting; only opening keeps one | the same |
| An old version is shown for the one the space has | only the version its list has opens | the same, `only_the_very_version_the_space_has_stays` |
| Who was taken out still reads what they had opened | off the disk when the device hears it; no answer opens it for 30 days at the most | `an_opened_shared_file_goes_with_the_membership`, `nothing_opens_after_thirty_days_unheard_nor_with_the_clock_set_back` |
| What was opened fills the disk | 64 MB, the oldest goes first; what is kept waits when the disk is near full | `what_was_opened_stays_within_its_limit` |
| What is kept outlives the right to read it | it goes as what was opened does | `a_shared_file_kept_here_opens_though_it_never_was` |
| Something else than what was picked is kept | an id names one space, and one item or one folder | `a_pin_is_one_file_of_an_item_or_a_whole_folder` |
| A save whose file is gone brings it back, or lands under a name nobody chose | held before anything is written, in the sealed queue, until the person says | `a_save_whose_file_was_deleted_meanwhile_waits_for_the_person`, `a_save_whose_file_was_renamed_meanwhile_waits_for_the_person` (`app/org`) |
| One that is held keeps the others back, or is forgotten at a restart | it is passed over in its turn, and stands on the disk | the same |
| The page's answer names a file outside the queue | only one that waits is taken, and its name is made from its id | `a_kept_files_id_is_never_a_path` |
| Two saves of one file go in the wrong order, or beside each other | the second waits for the first and is made from it | `a_save_over_a_file_with_no_connection_is_its_next_version` |
| A rename falls on another item's file of that name | by the item's id | `a_rename_is_shown_on_its_own_item_and_on_what_was_saved_before_it`, `a_rename_with_no_connection_shows_at_once_and_is_sent_with_what_is_saved` |
| It is lost at a restart, or its names can be read on the disk | kept sealed to the device key | the latter |
| It writes over, or brings back, what somebody else did meanwhile | a taken name gets a number; what is gone stays gone | `a_rename_that_comes_second_takes_nobodys_file` |
| A new file under the old name lands on the renamed one | it waits for the rename, and is made from nothing | `a_new_file_under_the_name_one_was_renamed_from_is_a_file_of_its_own` |
| It goes out of the shared folder, to people who could not read it | refused on the device | `a_rename_with_no_connection_shows_at_once_and_is_sent_with_what_is_saved` |
| One the space refuses is tried for ever, or dropped in silence | the users service's own word lets it go, and Files says so | `a_rename_the_space_refuses_is_said_and_let_go` |
| Who renames another's file may then take it back, for good | the author's own signature goes with the file | `a_renamed_file_stays_its_authors` |
| A file moved to another space or shared folder is lost on the way | the original goes to Trash only after the queue has sent the copy | `a_file_goes_from_one_space_to_another_and_back`, `a_file_goes_from_one_shared_folder_to_another_and_back` |
| It is read there by people nobody named | asked first, with who reads it; under a free name, not in a folder of its name | the same, `a file moves to another space once it is asked`, `a file moves to another shared folder once it is asked` |
| What somebody changed meanwhile goes to Trash with the original | its mark is compared first: it stays, and that is said | the first |
| Someone with the disk reads what is on its way | sealed to the device key, as the queue is | the first |
| A delete in a space is for good, or lost at a restart | it is a rename into the item's Trash | `what_is_deleted_in_a_space_is_in_its_trash_and_comes_back` |
| Putting back writes over what is there by now | a taken name gets a number, that of another item too | the same |
| "Put back" names a file that is not in Trash, or "Delete" one that is | refused on the device | the same |
| A save over a file somebody deleted meanwhile lands in Trash unseen | a file in Trash is not found by its mark: the save is held | `a_save_whose_file_is_in_trash_by_now_waits_for_the_person` |
| App 0.14 cannot open an item in which a file was renamed | a field it passes over | `an_older_app_reads_an_item_with_a_renamed_file` |
| A device taken out of the account keeps the lists, or what was opened | they go where it learns it left | `no_list_stays_once_the_device_left_the_account`, `nothing_opened_stays_once_the_device_left_the_account` |

## Completion checks

Organisations are on (2026-12-07). Each check and where it is exercised
(`core/accounts/keys/tests/keys.rs` unless named):

- App and stock Git paths use these namespaces: `app/tauri/src/shared.rs`,
  `core/git/remote/src/shared.rs`; `an_organisation_founded_shared_with_git_only_and_left`
  (`app/tauri/src/e2e_org.rs`).
- Narrow folder and repository grants route correctly:
  `narrow_file_grants_reseal_only_the_selected_namespace_and_never_give_readers_write_access`.
- Offline conflicts: `durable_shared_file_intents_preserve_concurrent_versions_and_retry_idempotently`.
- Resumable rewrite and repair (the optional re-encryption):
  `an_interrupted_reseal_keeps_the_old_head_and_resumes_with_a_disk_down`.
- A revoke re-encrypts nothing, the chain reads history, entries only from
  writers, no stored name shared across namespaces:
  `revoking_reencrypts_nothing_and_the_chain_reads_history`; key
  substitution, dropped or reordered chunks and key switches in
  `core/accounts/keys/src/content.rs`'s own tests.
- Cross-account reads and one-disk loss:
  `shared_files_are_independently_owned_sealed_and_revoked`.
- Founder departure: `private_git_packs_and_settings_survive_founder_leaving`
  (`core/git/remote/tests/shared.rs`).
- Revoked-device refusal: `a_revoked_device_never_gets_the_key_new_data_is_sealed_under`,
  `a_revoked_device_loses_reads_and_writes_at_the_boxes_at_once`.
- Read, Write and Manage boundaries:
  `worker_attestation_cannot_authorize_an_unsigned_acl_privilege`,
  `a_ticket_stops_when_its_writer_loses_write`, and the Worker's tests.
- Recovery without an old MLS provider:
  `recovered_key_archive_restarts_mls_after_all_old_devices_are_removed`.
- Extracted policy proofs: `content::advance` (permission, delete by owners,
  head binding, tombstones, no wrap, stale predecessors; position and reseal
  rules by tests)
  (`proofs/code/accounts-lean/AccountsProofs/Content.lean`); the chain
  walk, anti-rollback, sealing under the current epoch and an album's grant
  (`AccountsProofs/Epochs.lean`); the who-hiding rules in
  `proofs/model/Accounts/WhoHidden.lean`; epoch secrecy, readability, the
  revoke without reseal and authenticity in
  `proofs/model/Storage/KeyHierarchy.lean`.

This document does not claim a proof of the cryptographic libraries,
physical erasure of a malicious box's old copies, or secrecy of already copied
plaintext from a former reader.

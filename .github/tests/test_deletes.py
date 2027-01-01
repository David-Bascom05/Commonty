#!/usr/bin/env python3
# What deletes for good (.github/deletes.py): every function that does is here,
# with why it may. Run: python3 -B .github/tests/test_deletes.py
#
# One that starts by itself (a clock, a sync, a start of the app) names what it
# must know first, in words of its own: whose lists were read and how new they
# are, and that what it could not read, or a date ahead of now, keeps the thing.
# "Not found" and "could not be read" are not that. A new function, or a new
# caller by itself of one that a person asks for, is read by a second person.
#
# This list does not see what is written over or renamed over, a page's
# script, a shell script or a Nix file, nor who calls a wrapper that has a name
# of its own: one that hands on what others give it goes into deletes.py's CALL.
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import deletes  # noqa: E402

# its own half-written file, scratch, socket or lock, or what it makes again
OWN = "its own, or made again"
# hands a delete on: its callers are here, if deletes.py knows its name
CARRIES = "carries another's"
# a person asked for this one, just now
ASKED = "a person asked"
# a note, a request or a queued step that was answered, or is spent
SPENT = "answered or spent"

MAY = {
    "app/agent/src/bin/commonty-cli.rs": {OWN: "ssh take_to whole"},
    "app/agent/src/browser.rs": {ASKED: "untell"},
    "app/agent/src/install.rs": {OWN: "install replace", ASKED: "uninstall"},
    "app/agent/src/ipc.rs": {OWN: "bind_in drop"},
    "app/agent/src/server.rs": {OWN: "drop start_as"},
    "app/ai/src/chatgpt.rs": {
        "a sign-in that is over, by the record just read: signed out by the person, or refused by OpenAI": "clear",
        "the account's list, read just now, has the device taken off, OpenAI confirmed its sign-in's end or its key is gone, and the person is told": "end_removed",
    },
    "app/ai/src/keys.rs": {"the owner removed that key, and the removal is kept; a list not read removes none": "clear"},
    "app/ai/src/lib.rs": {
        CARRIES: "purge",
        "a person deleted that chat, and the deletion is kept; one not read clears nothing": "clear_chats",
    },
    "app/core/src/crash.rs": {
        ASKED: "drop_all remove",
        SPENT: "adopt_native",
        "a crash report that does not decode": "list",
        "only the newest reports wait": "keep",
    },
    "app/core/src/files.rs": {OWN: "replace_file"},
    "app/device/src/account.rs": {
        "the step was taken, can never be, or waited a day": "send_root_step",
    },
    "app/device/src/account/add.rs": {ASKED: "stop_joining"},
    "app/device/src/again.rs": {
        "storage a sign-in made that did not go through; one that did was put in place first": "begin",
        "a replaced storage once each folder to carry was listed and is empty; not listed keeps it": "emptied",
        "the same bytes, or a later one an app keeps here, are in place; what does not read is set aside, a write never finished goes": "move_all",
        SPENT: "not_taken taken",
    },
    "app/device/src/android.rs": {OWN: "background_test keystore_test"},
    "app/device/src/box_keys.rs": {"a conflict copy read whole, once the file has every key in it": "join_box_keys"},
    "app/device/src/crash.rs": {ASKED: "java_switch", SPENT: "adopt_java"},
    "app/device/src/devkey.rs": {
        "Passwords' keys for this device's apps, made again when gone: only once this PIN opened the device key and not them, and no unfinished entry or password made lately is sealed with them": "passwords_out",
        "the second copy of Passwords' keys, while a new PIN is put in place: the one in place was read back the same, or is the one the device's PIN opens": "change_pin next_in_place",
        "a spare of the device key: the device's own opened with this PIN, and no sign-in still needs the spare": "spares_out",
        SPENT: "not_one_pin",
    },
    "app/device/src/emoji.rs": {ASKED: "emoji"},
    "app/device/src/files.rs": {ASKED: "own_files"},
    "app/device/src/here.rs": {"the account removed this device: its own list of what to bring": "here_forget"},
    "app/device/src/hooks.rs": {SPENT: "ended_said"},
    "app/device/src/kept.rs": {CARRIES: "gone", OWN: "keep tidy"},
    "app/device/src/links.rs": {
        CARRIES: "ask",
        "the copy a conflict set aside, once read: an end in either stands": "keep_link",
        "a person ended the link, or its end is past by the users service's signed time and in the index it holds; the order is given first, and only the link's sealed copy goes": "link_ends",
        "the list now ordered names the pack no more, or none ever did; only a link's sealed copy goes": "link_show",
        SPENT: "link_send",
    },
    "app/device/src/links/added.rs": {"a person pressed Delete or Add for what came through their link, or Add put it in their library first: the file goes to the trash of Files, and only one in a folder of their own links": "links_brought_drop", "the link ended, nothing waits for it at the links site, which said so just now, and two minutes went by: the key to what was added": "link_collects"},
    "app/device/src/net.rs": {CARRIES: "delete"},
    "app/device/src/held.rs": {
        "this storage had it and a box has it since, or it was deleted there; with the disk nearly full, storage alone has it": "let_stored_go",
        "the person deletes it: the second copy storage has goes too": "held_let_go",
        "the person let it go while it went from here into storage: its kept file is missing from a folder that reads, with the app still unlocked": "give_once",
    },
    "app/device/src/on_tv.rs": {
        "copies made for this TV alone, by a TV that was removed or is let in anew": "forget_files",
        "a copy of a picture the TV's list no longer names": "keep_only",
    },
    "app/device/src/saves.rs": {
        "the exact versions this save let go, or the save given to storage": "give_one",
        "a copy of it was set aside": "look_at",
        CARRIES: "delete unlink",
        "storage has the text, or the removal, on its disk": "given",
        "the boxes have it; not known is no": "sent",
        "only the note of a save the boxes had, a day after it; no text is in it": "held",
        "its text was read back from storage, its removal is there, or only a name was left of it": "give_left",
    },
    "app/device/src/shelf.rs": {OWN: "remove with"},
    "app/device/src/shared.rs": {"its replacement was read back whole": "migrate_legacy_outbox"},
    "app/device/src/shared/across.rs": {"the note of a move alone, never a file: the move is done, taken back or given up": "across_done"},
    "app/device/src/shared/names.rs": {"a rename kept here: the space has it, or refused it": "name_done"},
    "app/device/src/shared/placed.rs": {"the kept file it was about was sent, or let go by the person": "beside_done"},
    "app/device/src/shared/waiting.rs": {
        # what is shown of a space's list, sealed; the files are on the boxes
        "the users service, asked now, says the account is in no such space": "space_read_behind",
        "the account removed this device: made again from the boxes": "space_lists_forget",
    },
    "app/device/src/shared/opened.rs": {
        "this device's sealed copy of an opened file its own list no longer has; the space's file stays on the boxes": "opened_change_held",
        "the account removed this device: copies of files that are on the boxes": "opened_forget",
    },
    "app/device/src/signin.rs": {CARRIES: "delete"},
    "app/device/src/tvs.rs": {"the record of a TV that the users service has as removed, which it said just now": "forget_tv"},
    "app/device/src/uploads_list.rs": {"nothing is left to upload in it; one that did not open was set aside": "write"},
    "app/dictation/src/known.rs": {ASKED: "remove", OWN: "set_up"},
    "app/games/src/games.rs": {"the sealed one was read back the same": "seal_before"},
    "app/games/src/games_worlds.rs": {OWN: "drop new upload"},
    "app/git/src/beside.rs": {CARRIES: "delete"},
    "app/git/src/ci.rs": {
        OWN: "send_to_box store_run unrun_run",
        # by itself: the run is stored and the list this job was on is saved
        # without it; one it could not store stays, with its files. Results
        # only on the box that gave them back
        "a finished job's sealed files, after its run is stored or it failed": "clear_spent",
    },
    "app/git/src/gitworld.rs": {CARRIES: "delete", OWN: "push_large"},
    "app/keystore/src/file.rs": {CARRIES: "delete_key"},
    "app/keystore/src/lib.rs": {CARRIES: "remove_private", OWN: "tidy_private"},
    "app/keystore/src/tpm.rs": {CARRIES: "delete_key"},
    "app/mail/src/drafts.rs": {
        SPENT: "keep_open not_sent",
        "a copy of it was set aside": "note_at",
    },
    "app/mail/src/mail.rs": {"the boxes hold the message and the inbox safely; not known is no": "take_in_mail"},
    # the opened messages kept on this device (a cache: each is in storage too)
    # how far a picked file of old mail was read, on this device alone
    "app/mail/src/old_files.rs": {SPENT: "gone"},
    "app/mail/src/opened.rs": {OWN: "drop keep remove shelf", ASKED: "clear"},
    "app/movies/src/movies.rs": {CARRIES: "delete", ASKED: "forget_tmdb_token"},
    "app/music/src/catalogue/keep.rs": {OWN: "clear prune remove"},
    "app/music/src/music.rs": {CARRIES: "delete"},
    "app/pages/src/pages_boxes.rs": {CARRIES: "delete"},
    "app/pages/src/pages_sync.rs": {"only this device's own updates, under a whole snapshot thirty days on the boxes": "compact"},
    "app/pages/src/shared.rs": {"this device's copy of what waited to go out: it was just compared with, or written into, the shared content, and stands in the list read after; what could not be read or written keeps it": "turns",
        "only this device's own updates and older snapshots, in a shared content: the snapshot that has every change of theirs was written by an earlier turn and just read back from the boxes, whole": "write_turn"},
    "app/pages/src/shared_files.rs": {"this device's copy of a large file: it stands in the shared content, written there just before or found there": "send_one"},
    # Passwords turned off, or this device removed: its copy of the shared folders
    "app/passwords/src/folders.rs": {ASKED: "drop_all"},
    "app/passwords/src/passwords.rs": {
        "a deleted entry's files: every entry, Trash and conflict copies too, was read and names them no more, still so after a sync begun since in which the boxes answered and every device's files were read; and a deleted Send's own file, by the same rule": "drop_unnamed",
    },
    "app/photos/src/photos_locked.rs": {OWN: "done_with"},
    "app/photos/src/photos_filing.rs": {OWN: "done_with"},
    "app/photos/src/photos.rs": {CARRIES: "delete", ASKED: "photos", OWN: "save_new settle"},
    "app/projects/src/you.rs": {SPENT: "save"},
    "app/tauri/src/agent.rs": {ASKED: "files"},
    "app/tauri/src/agent_kept.rs": {ASKED: "remove"},
    "app/tauri/src/monty.rs": {ASKED: "memory"},
    "app/tauri/src/webdata.rs": {OWN: "tidy_in"},
    "app/translate/src/lib.rs": {ASKED: "delete handle", OWN: "download"},
    "app/translate/src/models.rs": {OWN: "one take"},
    "app/translate/src/selftest.rs": {OWN: "run"},
    "app/updater/src/updater.rs": {OWN: "clear download replace"},
    "core/accounts/client/src/transport.rs": {CARRIES: "call"},
    "core/accounts/keys/src/content_recovery.rs": {
        OWN: "export_with_keys verify_synthetic_recovery",
        "every earlier list is covered by the one in force": "retire_legacy_manifests",
    },
    "core/accounts/keys/src/ring.rs": {"the group's newer state takes its place": "commit_inner fall_behind join"},
    "core/accounts/worker/src/allowance.rs": {"a day's count, past its day": "allowance_check_inner"},
    "core/accounts/worker/src/content.rs": {
        SPENT: "gate refs write_unsaved",
        "a thing never saved, past the wait for its first save": "sweep",
    },
    "core/accounts/worker/src/glue.rs": {CARRIES: "store"},
    "core/accounts/worker/src/guestbook.rs": {"an invite or a grant the guest book no longer has": "guests_settle"},
    "core/accounts/worker/src/held.rs": {"the ask is no longer waiting and its link has expired": "held_prune"},
    "core/accounts/worker/src/invited.rs": {"an invitation answered, withdrawn or past its 30 days, or of an account or a record that is gone": "invited uninvite"},
    "core/accounts/worker/src/mailside.rs": {SPENT: "mail_answered"},
    "core/accounts/worker/src/mls.rs": {"past what a group's log keeps": "evict_for", SPENT: "post"},
    "core/accounts/worker/src/orgs.rs": {SPENT: "post"},
    "core/accounts/worker/src/service.rs": {
        ASKED: "email mailbox_delete",
        SPENT: "ack_one batch drop_stale_notices mailbox_put password_finish",
        CARRIES: "forget_account with_writes",
        "closed, not restored, and the log's time is past its last day": "expire_due",
        "a word of a device not heard from for 37 days, by this service's clock; said again when it next reads": "kinds_known",
    },
    "core/ai/box/src/files.rs": {"the note that a download is wanted, never the model: it is whole, wrong or stopped": "fetch stop"},
    "core/ai/box/src/main.rs": {OWN: "run"},
    "core/ai/runtime/src/store.rs": {ASKED: "remove", OWN: "receive verify"},
    "core/backup/src/files.rs": {OWN: "give_name step_aside write_whole"},
    "core/backup/src/running.rs": {OWN: "begin drop"},
    "core/backup/src/permit.rs": {"a permit for this disk as it is now: a checked backup holds all of it, or the person typed its size": "erase_disk"},
    "core/buckets/src/s3.rs": {ASKED: "remove"},
    "core/buckets/src/service.rs": {ASKED: "delete"},
    "core/ci/executor/src/adapter.rs": {OWN: "remove_staged"},
    "core/ci/executor/src/cache.rs": {OWN: "drop evict keep overlay sweep"},
    "core/ci/executor/src/disks.rs": {OWN: "destroy"},
    "core/ci/executor/src/guest.rs": {OWN: "write_report"},
    "core/ci/executor/src/host.rs": {OWN: "drop"},
    "core/ci/executor/src/lib.rs": {OWN: "atomic_write"},
    "core/cli/src/bin/commonty-agent.rs": {OWN: "newest"},
    "core/cli/src/install/command.rs": {OWN: "drop"},
    "core/cli/src/install/stick.rs": {OWN: "with_ticket"},
    "core/cli/src/releases/publish.rs": {OWN: "notice"},
    "core/cli/src/shared/admission.rs": {OWN: "admit"},
    "core/cli/src/shared/release.rs": {OWN: "download"},
    "core/cli/src/shared/releaselog.rs": {OWN: "append"},
    "core/cli/src/shared/rollout.rs": {SPENT: "save"},
    "core/compute/box/src/games.rs": {OWN: "forget"},
    "core/compute/box/src/host.rs": {
        OWN: "backing create halt replace_file seed",
        ASKED: "rebuild",
        "in Trash and asked for by its owner, or 90 days of signed time after a close": "run",
    },
    "core/compute/program/src/main.rs": {OWN: "serve"},
    "core/control/agent/src/feed.rs": {"a note under /run of whose AI it is, said again each look; the controller answered just now, and without an answer it stays": "say_owner"},
    "core/control/jobs/src/objects.rs": {CARRIES: "remove"},
    "core/control/agent/src/enrollment.rs": {SPENT: "refresh"},
    "core/control/agent/src/private.rs": {OWN: "start_public"},
    "core/control/worker/src/enrollment.rs": {"a tunnel or name no box of the record has": "sweep"},
    "core/control/worker/src/glue.rs": {
        CARRIES: "remove",
        SPENT: "hints_store oidc_table",
        "a record the kept state no longer names": "gc",
    },
    "core/drive/src/space.rs": {"the old name in a space, at the version the person moved, once its bytes are there under the new one; changed since, both stay": "rename"},
    "core/drive/src/stage.rs": {
        ASKED: "record",
        "a deletion a person made in the folder, sent for the version they saw; changed since, it stays": "call",
    },
    "core/feed/src/local.rs": {OWN: "listen"},
    "core/games/box/src/lib.rs": {OWN: "copy_pieces take_out"},
    "core/games/runner/src/confined.rs": {CARRIES: "remove", OWN: "create write"},
    "core/games/runner/src/game.rs": {OWN: "start", ASKED: "try_anew"},
    "core/games/runner/src/main.rs": {OWN: "main"},
    "core/games/runner/src/serve.rs": {SPENT: "take"},
    "core/games/runner/src/world.rs": {
        OWN: "clear_unfinished put save",
        "a backup whose files the good one before it holds too, byte for byte, or one past the number or the room kept; where only one can stay beside a new one, that one was read to its end first": "let_go",
    },
    "core/git/box/src/bin/commonty-git-box.rs": {OWN: "bundle"},
    "core/git/box/src/scan.rs": {
        OWN: "unserve",
        "a copy of it was put aside": "access_of",
        "a tip a newer one that checks out replaces": "repo",
    },
    "core/git/box/src/talk.rs": {"its writer's own space, read now, no longer has it, or it never checks out": "intake"},
    "core/git/keys/src/server.rs": {OWN: "drop"},
    "core/git/remote/src/app.rs": {
        OWN: "archive first_look forget forget_cards mirror mirrored pack_coming run_one whole",
        "this device's copy of a repository its owner deleted since": "drop_deleted",
    },
    "core/git/remote/src/area.rs": {CARRIES: "delete lfs_delete", OWN: "lfs_put_reader lfs_put_while"},
    "core/git/remote/src/caches.rs": {
        ASKED: "delete",
        "a build's cache, past the days its owner set": "expire",
    },
    "core/git/remote/src/ci.rs": {ASKED: "delete", OWN: "store"},
    "core/git/remote/src/dispatch.rs": {SPENT: "take"},
    "core/git/remote/src/environments.rs": {ASKED: "delete forget"},
    "core/git/remote/src/gitcli.rs": {OWN: "drop"},
    "core/git/remote/src/lfs.rs": {OWN: "download store_public"},
    "core/git/remote/src/mirrors.rs": {OWN: "trim_under"},
    "core/git/remote/src/packages.rs": {ASKED: "delete", OWN: "oci publish"},
    "core/git/remote/src/releases.rs": {ASKED: "drop_files drop_records", OWN: "copy_files reads_back"},
    "core/git/remote/src/left_out.rs": {CARRIES: "delete lfs_delete"},
    "core/git/remote/src/repo.rs": {
        OWN: "in_packs move_to_with pack_reached transfer_lfs",
        ASKED: "delete_now delete_with rename_with",
        SPENT: "finish_delete send try_history try_purge",
        "everything is written and answered for in the new place": "finish_move",
        "the public copy of a repository that went private": "clean_public",
        "the owner's order to delete the repository is written, and no newer one is under its name": "clear_private remove_from",
    },
    "core/git/remote/src/runs.rs": {OWN: "artifacts_commit", SPENT: "advance leave"},
    "core/git/remote/src/secrets.rs": {ASKED: "remove renamed set_on_failure"},
    "core/git/remote/src/serve.rs": {OWN: "drop handle"},
    "core/git/remote/src/shared.rs": {CARRIES: "delete_repository"},
    "core/git/remote/src/stars.rs": {ASKED: "list_shown star"},
    "core/git/remote/src/storage.rs": {CARRIES: "delete"},
    "core/git/view/src/search.rs": {OWN: "forget"},
    "core/links/boxes/src/serving.rs": {CARRIES: "run"},
    "core/links/src/door.rs": {OWN: "sweep", "the users service's signed answer says the list ended, or the room is full and it does not hold; the member's devices give it again": "refresh"},
    "core/links/src/inbox.rs": {OWN: "leave take tidy", "a device of the account's says, signed, that it has the file in storage": "collected"},
    "core/links/src/pieces.rs": {OWN: "keep_only new read trim"},
    "core/loopback/src/http.rs": {OWN: "drop"},
    "core/loopback/src/kept.rs": {CARRIES: "remove"},
    "core/monty/src/memory.rs": {ASKED: "delete_all"},
    "core/movies/convert/src/bin/commonty-movies-convert.rs": {OWN: "main"},
    "core/movies/store/src/lib.rs": {
        "its days in Trash, on a library read just now": "purge",
        "marked long enough by the mark's clock and this device's, no date ahead of now, every record read": "free",
    },
    "core/movies/store/src/outlived.rs": {
        "a record another device had deleted, seen in a view of storage at most a day old: out of its Trash and changed since by the app alone, or its film's file known to be deleted too; a file only not listed, or a record not read, keeps it": "settle",
    },
    "core/music/store/src/lib.rs": {
        ASKED: "clear_history",
        OWN: "drop_cache",
        "marked long enough by both clocks, no date ahead of now, storage read again first": "free_due",
    },
    "core/network/src/boxside.rs": {OWN: "attach_socket"},
    "core/pages/engine/src/lib.rs": {ASKED: "delete_block delete_page delete_row give_back put_back_row remove_schema star"},
    "core/passwords/src/api.rs": {
        ASKED: "api screen shared_screen",
        OWN: "upload",
        "thirty days in Trash by a time another computer confirmed": "empty_trash",
    },
    "core/passwords/src/draft.rs": {
        SPENT: "drop_all drop_one",
        "a draft thirty days old, or cut short; one that cannot be read stays": "read_all",
    },
    "core/passwords/src/icons.rs": {OWN: "clear"},
    "core/passwords/src/recent.rs": {ASKED: "drop_all remove"},
    "core/passwords/src/vault.rs": {
        CARRIES: "apply delete_version purge",
        # a person made one entry of the two versions; what it was made from stays in storage's history
        ASKED: "delete_folder delete_grant delete_send put_joined",
        "a Send past the day the person chose for it, in every version there is, and its link opens no more": "delete_past_sends",
        OWN: "add_attachment_record",
    },
    "core/photos/store/src/library.rs": {
        ASKED: "album",
        OWN: "write_packs",
        "asked for, or its days in Trash": "purge",
        "marked long enough by both clocks": "gc",
        "once a week: what purge and gc let go": "weekly",
    },
    "core/photos/store/src/shared.rs": {CARRIES: "delete"},
    "core/records/store/src/rejoin.rs": {
        "all the old journal held is on this disk in the new one, or was made again there; a log the list lacks is not one never sent": "close_left switch",
    },
    "core/records/store/src/store.rs": {
        "two listed devices agreed to the checkpoint over it, or the only one did, and this box gave that back whole, every page; what could not be read keeps it": "publish",
    },
    "core/storage/media/src/cache.rs": {OWN: "forget remove trim"},
    "core/storage/net/src/ai.rs": {
        ASKED: "turn",
        "the AI switch an earlier owner left on, never the model: both spaces read just now; one that cannot be read stays": "is_on",
    },
    "core/storage/net/src/adders.rs": {CARRIES: "owners_now"},
    "core/storage/net/src/bin/commonty-storage.rs": {OWN: "public"},
    "core/storage/net/src/bin/retention/custodian.rs": {
        OWN: "bootstrap_root_index migrate_commitments serve",
        SPENT: "cached_time",
        "the view it was made for is gone": "drain_checkpoint_gc remove_view_checkpoints",
        "a clock that ran towards an end, as the thing is held again": "observe_coverage_resumable observe_receipt_coverage",
    },
    "core/storage/net/src/bin/retention/rootfs.rs": {CARRIES: "remove", OWN: "publish"},
    "core/storage/net/src/bin/retention/snapshots.rs": {
        OWN: "held_sizes_bounded prune_sizes",
        "a newer snapshot of the same disk is whole": "run",
    },
    "core/storage/net/src/closed.rs": {"the log says the close expired, and 90 days of signed time are over; no time, no pass": "pass"},
    "core/storage/net/src/disks.rs": {CARRIES: "delete"},
    "core/storage/net/src/public.rs": {
        "a newer record is published": "put_record",
        "no record or staging names it, all of them read, past the days old ones are kept": "sweep_checked",
    },
    "core/storage/net/src/records.rs": {
        "a copy was put aside; and one put aside 90 days ago by the box's clock and the asking device's, no date ahead of now": "drop_one",
    },
    "core/storage/net/src/removed.rs": {CARRIES: "erase_space", "a signed decision that the account is erased": "erase_noted"},
    "core/storage/net/src/server.rs": {
        CARRIES: "answer_now",
        SPENT: "join",
        "an upload never finished, a day after it came": "expire_staged_after file_staged",
    },
    "core/storage/net/src/service.rs": {SPENT: "search"},
    "core/storage/net/src/shared.rs": {CARRIES: "delete perform"},
    "core/storage/net/src/tv_give.rs": {
        "a TV's pass from before the one the users Worker has ordered, which this box holds": "older_passes_go",
        "a copy sealed for one TV: the list before named it and the new one, on this box, does not": "tidy",
        "a copy sealed for one TV, which the Worker has as removed": "clear_shelf",
    },
    "core/storage/sim/src/remote.rs": {"the simulator's files, in memory": "delete"},
    "core/storage/sim/src/shared.rs": {"the simulator's files, in memory": "own_delete"},
    "core/storage/store/src/adding.rs": {SPENT: "ask clear withdraw"},
    "core/storage/store/src/adding/tv.rs": {SPENT: "withdraw"},
    "core/storage/store/src/boxes.rs": {CARRIES: "delete remove_flushed", OWN: "bootstrap_retention open_local write_whole"},
    "core/storage/store/src/cli.rs": {ASKED: "run"},
    "core/storage/store/src/backup.rs": {
        ASKED: "backup_abort",
        "the backup is committed: its upload's own notes": "backup_commit",
        "an upload's own notes, untouched for 14 days": "backup_expire",
    },
    "core/storage/store/src/based.rs": {
        "the versions a save given again takes the place of, once the save itself is there": "put_for",
    },
    "core/storage/store/src/client.rs": {
        OWN: "append_to_bundles move_bundle read_chunk_as tell trim_kept write_chunks",
        CARRIES: "drop_stripe",
        SPENT: "commit_again finish_join_as finish_join_with hand_over_from refresh_account send_catalog sync_take_timed",
        "the key is saved in its new form": "open",
        "its piece is whole on another box, and the pieces sit apart without this one": "drain_from drop_strays",
        "no record of the stripe puts the piece there, and its box answers now": "clean_strays",
        "the new cut is whole on the boxes and every box has the list that names it; after a ratio set by hand, the other devices' lists were read too": "drop_migrated",
        "a bundle the catalog knows has the same bytes": "drop_second_files",
        "its save is in the catalog": "take_inbox",
        "the device was taken off, and its last catalog was taken in first": "revoke sync_finish_timed",
        "a person ran it; nothing uses the bundle, and every device still in use has seen it marked": "gc",
    },
    "core/storage/store/src/direct.rs": {"the bundle is stored on the boxes as this very stripe": "drop_cached"},
    "core/storage/store/src/filing.rs": {
        "the item is on the account's list, all of it read, and the list is whole on the boxes now: put there once its file was found whole there, or once its phone gave it up": "clear",
    },
    "core/storage/store/src/folder.rs": {CARRIES: "remove"},
    "core/storage/store/src/here.rs": {
        # copies of what the boxes hold; what was not sent yet is in cache/
        OWN: "put trim",
        "the account removed this device: copies only": "forget_here",
    },
    "core/storage/store/src/kept.rs": {"a copy of it was set aside": "give_up_damaged"},
    "core/storage/store/src/last_word.rs": {CARRIES: "delete_catalog"},
    "core/storage/store/src/nofollow.rs": {CARRIES: "remove_dir remove_file remove_strict"},
    "core/storage/store/src/outbox.rs": {
        SPENT: "acknowledge",
        OWN: "discover_legacy",
        "what waited is on the boxes: its note is gone, not unreadable": "reclaim",
    },
    "core/storage/store/src/paged.rs": {OWN: "clean drop remove_other_generations"},
    "core/storage/store/src/paged_set.rs": {OWN: "save"},
    "core/storage/store/src/pin_ledger.rs": {"the list now in force is written, or its commit retired": "collect migrate"},
    "core/storage/store/src/public.rs": {OWN: "trim"},
    "core/storage/store/src/purge.rs": {
        CARRIES: "remove",
        SPENT: "clear",
        "an owner's signed purge, newer than the last one run": "finish finish_history",
        "the same purge, and no other name holds the same bytes": "collect",
    },
    "core/storage/store/src/recovery.rs": {OWN: "drop export_with_policy put"},
    "core/storage/store/src/recovery_client.rs": {
        OWN: "retain_recovery_auxiliary verify_recovery_synthetic",
        SPENT: "verify_recovery_if_due",
        "a copy of it was set aside": "resign_home_pins",
        "a record past its end by signed time": "recovery_records",
    },
    "core/storage/store/src/reference_index.rs": {OWN: "collect discard_next merge_top remove_legacy"},
    "core/storage/store/src/repair.rs": {
        SPENT: "deliver",
        "the newest record that checks out does not put it on this box, or it is damaged and made again": "run_box_names",
    },
    "core/storage/store/src/retention.rs": {
        OWN: "bootstrap_pin_index publish",
        "no kept name holds the bytes: all of them read, and a full count since": "collect_object",
    },
    "core/storage/store/src/retention_lifecycle.rs": {
        CARRIES: "remove",
        SPENT: "poll_internal unindex_successor",
        "its wait begins again, or its bytes are purged": "forget_version observe_delete observe_publish",
        "the whole wait by signed time, and nothing live or pinned needs it": "reclaim",
    },
    "core/storage/store/src/retention_rpc.rs": {CARRIES: "dispatch", OWN: "serve"},
    "core/storage/store/src/round.rs": {CARRIES: "delete"},
    "core/storage/store/src/shared_authority.rs": {SPENT: "admit authorize challenge"},
    "core/storage/store/src/sent.rs": {"the calls noted there have their answers: the folder's own rename or deletion, known by the listing read since": "clear"},
    "core/storage/store/src/upload.rs": {OWN: "drop"},
    "core/storage/store/src/usage_index.rs": {OWN: "cache_dir create drop remove"},
    "core/voice/src/models.rs": {ASKED: "choose"},
}

# On its way in open pull requests, which so need not touch this file: a line
# moves up once it lands, and goes when its pull request is closed. Till then
# a delete put into a function of that name passes
COMING = {
    "app/device/src/downloads.rs": {OWN: "drop save"},
    "app/dictation/src/lib.rs": {ASKED: "remove"},
    "app/git/src/gitworld.rs": {OWN: "push_site"},
    "app/mail/src/drafts.rs": {SPENT: "no_note"},
    "app/mail/src/send.rs": {"the message went, or was deleted by its writer: its draft's files": "go send"},
    "app/people/src/post.rs": {SPENT: "give look"},
    "app/tauri/src/files_pictures.rs": {OWN: "keep open"},
    "core/accounts/worker/src/allowance.rs": {"a day's count, past its day": "token_check"},
    "core/ci/executor/src/host.rs": {OWN: "run"},
    "core/compute/box/src/host.rs": {OWN: "open", "a system disk older than the one the record names": "stage"},
    "core/control/agent/src/private.rs": {SPENT: "unfollow"},
    "core/git/remote/src/about.rs": {OWN: "count forget"},
    "core/git/remote/src/siteapp.rs": {OWN: "commit", SPENT: "note_suspended note_unbuilt run"},
    "core/git/remote/src/sites.rs": {OWN: "drop", ASKED: "drop_all"},
    "core/git/remote/src/whole.rs": {OWN: "made"},
    "core/passwords/src/recent.rs": {ASKED: "gone"},
    "core/photos/store/src/library.rs": {
        "asked for, or its days in Trash": "purge_read",
        "marked long enough by both clocks": "gc_read",
    },
    "core/sites/box/src/given.rs": {
        ASKED: "remove",
        "a newer signed record is here and names it no more": "drop_older show",
    },
    "core/storage/net/src/people.rs": {SPENT: "ask by_link check_with inside"},
}

# Taken away by those: a line goes with its function
GOING = {
    "app/photos/src/photos.rs": "photos",
    "core/accounts/worker/src/allowance.rs": "allowance_check_inner",
    "core/passwords/src/recent.rs": "drop_all",
    "core/photos/store/src/library.rs": "gc purge",
}

DELETES = """
fn a(&self) { self.store.delete(&name)?; }
fn b() { let _ = std::fs::remove_file(p); let _ = fs::remove_dir_all(d); }
fn c() { fn inner() { x.purge(id) } inner() }
fn d(w: &mut Writes) { w.delete.push(key); }
fn a2() { crate::nofollow::remove_file(p)?; }
fn a3() { files.iter().try_for_each(fs::remove_file)?; self.dir.remove(p)?; }
fn e() { zfs(&["destroy", &name]) }
impl S { fn f(&self, a: [u8; 32]) { sql.exec("DELETE FROM t WHERE x < ?", now) } }
"""

KEEPS = """
fn a(&self) { self.map.remove(&name); }
fn delete(&self, name: &str);
// fn b() { store.delete(&name) }
#[cfg(test)]
mod tests { fn t() { let c = '}'; fs::remove_file(p).unwrap(); } }
"""


def each(whys):
    return [(f, fn) for f, why in whys.items() for fns in why.values() for fn in fns.split()]


class Deletes(unittest.TestCase):
    def test_what_deletes_is_found_by_its_function(self):
        self.assertEqual(deletes.found(DELETES), ["a", "a2", "a3", "b", "d", "e", "f", "inner"])

    def test_what_does_not_is_not(self):
        self.assertEqual(deletes.found(KEEPS), [])

    def test_all_that_delete_are_listed_with_why(self):
        now = {(f, fn) for f, fns in deletes.now().items() for fn in fns}
        listed, going = each(MAY), {(f, fn) for f, fns in GOING.items() for fn in fns.split()}
        self.assertFalse(sorted(now - {*listed, *each(COMING)}), "deletes for good: add it to MAY with why it may, and what it must know first if it starts by itself")
        self.assertFalse(sorted({*listed} - now - going), "these delete nothing now: take them out of MAY")
        self.assertEqual(len(listed), len(set(listed)), "one is listed twice")


if __name__ == "__main__":
    unittest.main()

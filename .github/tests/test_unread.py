#!/usr/bin/env python3
# A read whose error is dropped (.github/unread.py): every file has at most as
# many as STILL says. Run: python3 -B .github/tests/test_unread.py
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import unread  # noqa: E402

# What a program cannot make again, or must not forget: a person's choices and
# unsent work, keys, counters that keep an older answer out. This list only
# gets shorter: never add to it or raise a number, and lower one with the
# change that takes the read away
STILL = {
    "app/agent/src/bin/commonty-cli.rs": 1,
    "app/device/src/control.rs": 1,
    "app/device/src/privnet.rs": 1,
    "app/device/src/signin.rs": 1,
    "app/mail/src/lists.rs": 1,
    "app/tauri/src/drive/bookmarks.rs": 2,
    "core/accounts/keys/src/content_recovery.rs": 1,
    "core/games/box/src/lib.rs": 1,
    "core/control/agent/src/feed.rs": 2,
    "core/control/agent/src/jobs.rs": 3,
    "core/control/agent/src/v2runtime.rs": 2,
    "core/feed/src/hub.rs": 1,
    "core/git/box/src/names.rs": 1,
    "core/git/remote/src/dispatch.rs": 3,
    "core/git/remote/src/notify.rs": 1,
    "core/git/remote/src/pulls.rs": 1,
    "core/git/remote/src/repo.rs": 2,
    "core/git/remote/src/runs.rs": 1,
    "core/loopback/src/kept.rs": 2,
    "core/storage/media/src/cache.rs": 1,
    "core/storage/net/src/allowance.rs": 1,
    "core/storage/net/src/bin/commonty-storage.rs": 1,
    "core/storage/net/src/copies.rs": 1,
    "core/storage/net/src/listed.rs": 2,
    "core/storage/store/src/client.rs": 10,
    "core/storage/store/src/recovery_client.rs": 3,
}

# Where nothing is lost: caches made again, files only shown, compared or
# cleared away, what the system says of itself. Sorted by reading each line
# once (2026-12-23); one that turns out to matter moves up. The two together
# may not grow
HARMLESS = {
    # what the kernel says of its disks, in files of /sys and /proc. One that
    # is not read leaves a filesystem unfrozen or a container closed, and then
    # any write there undoes the still point
    "core/backup/src/running.rs": 3,
    # a door's folder of parts that cannot be listed: nothing in it is let go
    "core/links/src/door.rs": 1,
    # a sealed piece in a door's cache: read from the boxes instead
    "core/links/src/pieces.rs": 1,
    # the note of which program holds a storage folder, only shown (#551)
    "core/storage/store/src/folder.rs": 2,
    # whether this device's copy of a bundle opens (#645): a copy that cannot
    # be read counts as not opening, so it is kept, never dropped
    "core/storage/store/src/whole.rs": 1,
    "core/storage/net/src/bin/commonty-storage-box.rs": 2,
    "app/agent/src/bin/commonty-cli.rs": 1,
    "app/agent/src/install.rs": 3,
    # what the kernel says of threads (/proc) and of the battery (/sys)
    "core/voice/src/power.rs": 2,
    "app/agent/src/peer.rs": 5,
    "app/agent/src/server.rs": 1,
    "app/computers/src/computers.rs": 2,
    "app/core/src/crash.rs": 3,
    "app/device/src/account.rs": 2,
    "app/device/src/android.rs": 1,
    "app/device/src/crash.rs": 4,
    "app/device/src/feed.rs": 1,
    "app/device/src/signin.rs": 1,
    "app/games/src/games_covers.rs": 2,
    "app/git/src/git.rs": 2,
    "app/mail/src/fetchers.rs": 1,
    "app/mail/src/lists.rs": 1,
    "app/mail/src/mail.rs": 2,
    "app/movies/src/movies.rs": 4,
    "app/photos/src/map.rs": 3,
    "app/photos/src/photos.rs": 1,
    "app/photos/src/photos_mend.rs": 2,
    "app/tauri/build.rs": 1,
    "app/tauri/src/agenttest.rs": 1,
    "app/tauri/src/drive/bookmarks.rs": 2,
    "app/tauri/src/drive/linux.rs": 2,
    "app/tauri/src/drive/read.rs": 2,
    "app/tauri/src/headless.rs": 1,
    "app/tauri/src/livecheck.rs": 2,
    "app/tauri/src/walk.rs": 6,
    "app/tauri/src/webdata.rs": 2,
    "app/updater/src/updater.rs": 1,
    "core/ci/executor/src/adapter.rs": 4,
    "core/ci/executor/src/disks.rs": 3,
    "core/ci/executor/src/engine.rs": 1,
    "core/ci/executor/src/host.rs": 1,
    "core/cli/src/install/ticket.rs": 1,
    "core/cli/src/releases/publish.rs": 1,
    "core/cli/src/shared/rollout.rs": 1,
    "core/compute/box/src/now.rs": 1,
    "core/control/agent/src/feed.rs": 1,
    "core/control/agent/src/jobs.rs": 2,
    "core/control/agent/src/observe.rs": 9,
    "core/games/runner/src/game.rs": 1,
    "core/games/runner/src/players.rs": 1,
    "core/git/box/src/scan.rs": 2,
    "core/git/remote/src/app.rs": 4,
    "core/git/remote/src/helper.rs": 1,
    "core/git/remote/src/mirrors.rs": 3,
    "core/git/remote/src/repo.rs": 8,
    "core/git/remote/src/runs.rs": 1,
    "core/git/view/src/search.rs": 3,
    "core/loopback/src/kept.rs": 1,
    "core/loopback/src/owner.rs": 1,
    "core/loopback/src/trust.rs": 2,
    "core/storage/ffmpeg/src/serve.rs": 2,
    "core/passwords/src/icons.rs": 1,
    "core/photos/import/src/plan.rs": 2,
    "core/storage/net/src/bin/retention/custodian.rs": 2,
    "core/storage/net/src/bin/retention/snapshots.rs": 1,
    "core/storage/net/src/disks.rs": 1,
    "core/storage/net/src/resource.rs": 1,
    "core/storage/net/src/status.rs": 2,
    # one of them the catalog read back after a save that failed (`on_disk`):
    # not to be read, the save has failed, as it is said. To be read with a
    # wait: next round
    "core/storage/store/src/client.rs": 7,
    # what was done of the keep records (`read_marks`): not to be read, every
    # stripe is looked at again. To be read with a wait: next round
    "core/storage/store/src/keeps.rs": 1,
    "core/storage/store/src/direct.rs": 1,
    "core/storage/store/src/public.rs": 2,
    "core/storage/store/src/recovery.rs": 1,
    "core/storage/store/src/recovery_client.rs": 6,
    "core/storage/store/src/retention_rpc.rs": 6,
    "core/storage/store/src/staging.rs": 1,
    "core/storage/store/src/usage_index.rs": 1,
}

# Counted with the Files drive (#388), which is on its way: delete this with it
COMING = {"app/tauri/src/drive/linux.rs", "app/tauri/src/drive/bookmarks.rs", "app/tauri/src/drive/read.rs", "core/storage/store/src/staging.rs"}

DROPPED = """
let a = fs::read(dir.join("a")).unwrap_or_default();
let b: Option<X> = std::fs::read(p(1, "a) b")).ok()
    .map(|b| b);
let c = fs::read_to_string(&f).map(|s| s.len()).unwrap_or(0);
if let Ok(d) = std::fs::read(&f) { go(d) }
let Ok(e) = fs::read(f.join("(")) else { return };
if let Some(g) = fs::read(&f).ok().and_then(|b| decode(&b).ok()) {}
for h in fs::read_dir(d).into_iter().flatten() {}
fn t() -> bool { fs::read(f).is_ok_and(|b| b == x) }
"""

KEPT = """
let a = kept::read(&f)?.unwrap_or_default();
let b = fs::read(&f)?;
let c = fs::read(&f).map_err(|e| e.to_string())?;
match fs::read(&f) { Ok(b) => b, Err(e) => return Err(e) }
// fs::read(&f).unwrap_or_default()
let d = fs::read("/proc/self/status").unwrap_or_default();
for p in fs::read_dir("/proc").into_iter().flatten() {}
let e = store.read(&f).ok();
#[cfg(test)]
mod tests { fn t() { let q = ['"', '}']; let a = fs::read(&f).ok(); } }
"""


class Unread(unittest.TestCase):
    def test_a_read_whose_error_is_dropped_is_found(self):
        self.assertEqual(unread.found(DROPPED), [2, 3, 5, 6, 7, 8, 9, 10])

    def test_a_read_that_says_why_is_not(self):
        self.assertEqual(unread.found(KEPT), [])

    def test_no_file_has_more_than_before(self):
        now = {f: len(lines) for f, lines in unread.now().items()}
        was = {f: STILL.get(f, 0) + HARMLESS.get(f, 0) for f in {*STILL, *HARMLESS}}
        more = {f: n for f, n in now.items() if n > was.get(f, 0)}
        self.assertFalse(more, "read a kept file with commonty_storage::kept::read: only no file is nothing (.github/unread.py lists the lines)")
        less = {f: n for f, n in was.items() if now.get(f, 0) < n and f not in COMING}
        self.assertFalse(less, "fewer now: lower these in STILL or HARMLESS")


if __name__ == "__main__":
    unittest.main()

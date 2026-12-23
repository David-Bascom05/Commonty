"""apt-update.sh and apt-install.sh against stand-ins for sudo and apt-get:
which cached .deb files are handed to apt, and what a failing mirror costs."""
import hashlib
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

GITHUB = Path(__file__).resolve().parents[1]

# two packages in the "index"; a download writes them into the archive folder
APT_GET = r'''#!/bin/sh
echo "$*" >> "$LOG"
case "$*" in
  *--print-uris*) printf "'http://m/a_1.deb' a_1.deb 1 SHA256:%s\n'http://m/b_1.deb' b_1%%3a2.deb 1 SHA256:%s\n" "$A" "$B" ;;
  *--download-only*)
    if [ -n "$FAIL_FIRST" ] && [ ! -e "$LOG.failed" ]; then touch "$LOG.failed"; exit 100; fi
    [ -e "$APT_ARCHIVES/a_1.deb" ] || { printf a > "$APT_ARCHIVES/a_1.deb"; echo fetched-a >> "$LOG"; }
    [ -e "$APT_ARCHIVES/b_1%3a2.deb" ] || { printf b > "$APT_ARCHIVES/b_1%3a2.deb"; echo fetched-b >> "$LOG"; } ;;
esac
'''


class AptInstall(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.tmp = Path(temp.name)
        for d in ("bin", "etc/sources.list.d", "archives", "cache"):
            (self.tmp / d).mkdir(parents=True)
        for name, text in (("sudo", '#!/bin/sh\nexec "$@"\n'), ("apt-get", APT_GET)):
            (self.tmp / "bin" / name).write_text(text)
            (self.tmp / "bin" / name).chmod(0o755)
        self.mirrors = self.tmp / "etc/apt-mirrors.txt"
        self.mirrors.write_text("http://azure.archive.ubuntu.com/ubuntu/\tpriority:1\nhttps://archive.ubuntu.com/ubuntu/\tpriority:2\n")
        for name in ("ubuntu.sources", "microsoft-prod.list"):
            (self.tmp / "etc/sources.list.d" / name).write_text("")

    def install(self, **env):
        env = dict(os.environ, PATH=f"{self.tmp}/bin:{os.environ['PATH']}", LOG=str(self.tmp / "log"),
                   APT_ETC=str(self.tmp / "etc"), APT_ARCHIVES=str(self.tmp / "archives"),
                   APT_CACHE=str(self.tmp / "cache"), A=hashlib.sha256(b"a").hexdigest(),
                   B=hashlib.sha256(b"b").hexdigest(), **env)
        out = subprocess.run(["bash", str(GITHUB / "apt-install.sh"), "a", "b"], env=env,
                             capture_output=True, text=True, check=True, timeout=30).stdout
        return out, (self.tmp / "log").read_text()

    def test_only_a_file_the_index_vouches_for_is_taken_from_the_cache(self):
        (self.tmp / "cache/a_1.deb").write_text("a")
        (self.tmp / "cache/b_1%3a2.deb").write_text("x")  # the right size, not the file
        (self.tmp / "cache/old.deb").write_text("o")
        out, log = self.install()
        self.assertIn("apt: 1 of 2 packages from the cache", out)
        self.assertNotIn("fetched-a", log)
        self.assertIn("fetched-b", log)
        # what is kept is what this run used, as it is now
        self.assertEqual({p.name: p.read_text() for p in (self.tmp / "cache").iterdir()},
                         {"a_1.deb": "a", "b_1%3a2.deb": "b"})

    def test_a_failing_mirror_goes_last_and_the_fetch_is_tried_again(self):
        out, log = self.install(FAIL_FIRST="1")
        self.assertIn("the next mirror first", out)
        self.assertEqual(log.count("--download-only"), 2)
        self.assertIn("ubuntu/\tpriority:9\nhttps://archive", self.mirrors.read_text())
        self.assertEqual(sorted(p.name for p in (self.tmp / "etc/sources.list.d").iterdir()), ["ubuntu.sources"])
        self.assertIn('Acquire::http::Timeout "15";', (self.tmp / "etc/apt.conf.d/99ci-timeouts").read_text())


if __name__ == "__main__":
    unittest.main()

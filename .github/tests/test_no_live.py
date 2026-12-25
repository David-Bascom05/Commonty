"""No test job reaches a live service (.github/no_live.py).

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""
import pathlib
import re
import sys
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(GITHUB))
import no_live  # noqa: E402
from test_workflows import jobs  # noqa: E402

# what deploys, or only moves labels and branches
NOT_TESTS = {"release.yml", "queue.yml", "queue-label.yml"}
CHECKOUT = re.compile(r"^( +)(- (?:name: .*\n +)?(?:if: .*\n +)?uses: actions/checkout@)", re.M)


class NoLive(unittest.TestCase):
    def test_each_pinned_host_of_ours_is_named(self):
        fleet = '{"sshDomain": "x.org", "a": "https://mail.x.org", "b": "https://x.org/p", "c": "https://notx.org", "d": "https://github.com"}'
        self.assertEqual(no_live.hosts(fleet), ["mail.x.org", "x.org"])
        real = no_live.hosts(no_live.FLEET.read_text())
        for h in ("storage", "users", "controller", "mail", "alerts", "unlock", "git", "crash"):
            self.assertIn(f"{h}.commonty.org", real)

    def test_only_the_app_itself_is_set_up_with_the_live_services(self):
        # a test's device takes Config::nowhere(), or names what it serves
        # itself: what the app does by itself after an unlock asks the services
        # its device was set up with
        live = re.compile(r"\bConfig::from_fleet\(\)(?!\.names_key)|\bDevice::(?:open|with_store)\(")
        found = {}
        for path in sorted((GITHUB.parent / "app").rglob("*.rs")):
            n = len(live.findall(path.read_text()))
            if n:
                found[str(path.relative_to(GITHUB.parent))] = n
        self.assertEqual(found, {
            # the app's own start, and that signin.rs reads the file whole
            "app/device/src/device.rs": 2,
            "app/device/src/signin.rs": 1,
            "app/tauri/src/lib.rs": 1,
            # --live-check, started by hand to look at the live services
            "app/tauri/src/livecheck.rs": 1,
        })

    def test_both_families_lead_nowhere(self):
        self.assertEqual(no_live.lines(["a.org"]), "0.0.0.0 a.org\n:: a.org\n")

    def test_every_job_with_the_code_takes_the_step_right_after_the_checkout(self):
        seen = 0
        for path in sorted((GITHUB / "workflows").glob("*.yml")):
            if path.name in NOT_TESTS:
                continue
            for name, job in jobs(path.read_text()).items():
                for at in CHECKOUT.finditer(job):
                    rest = job[at.end():]
                    step, _, after = rest.partition(f"\n{at.group(1)}- ")
                    # one that takes a few files runs none of our code
                    if "sparse-checkout:" in step:
                        continue
                    seen += 1
                    first = after.split(f"\n{at.group(1)}- ")[0]
                    self.assertIn("python3 .github/no_live.py", first, f"{path.name}, {name}: the step after the checkout")
        self.assertGreater(seen, 20)


if __name__ == "__main__":
    unittest.main()

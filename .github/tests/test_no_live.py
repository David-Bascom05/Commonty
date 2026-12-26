"""No test job reaches a live service (.github/no_live.py).

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""
import pathlib
import os
import re
import subprocess
import sys
import tempfile
import textwrap
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(GITHUB))
import no_live  # noqa: E402
from test_workflows import jobs, triggers  # noqa: E402

# what deploys, or only moves labels and branches
NOT_TESTS = {"release.yml", "queue.yml", "queue-label.yml"}
# the one job that reaches the live service, as the test account
# (docs/internal/restore-test.md). Never add another
LIVE, LIVE_JOB, LIVE_KEY = "restore-test.yml", "restore", "TEST_ACCOUNT_RECOVERY_KEY"
CHECKOUT = re.compile(r"^( +)(- (?:name: .*\n +)?(?:if: .*\n +)?uses: actions/checkout@)", re.M)


class NoLive(unittest.TestCase):
    def test_each_pinned_host_of_ours_is_named(self):
        fleet = '{"sshDomain": "x.org", "a": "https://mail.x.org", "b": "https://x.org/p", "c": "https://notx.org", "d": "https://github.com"}'
        self.assertEqual(no_live.hosts(fleet), ["mail.x.org", "x.org"])
        real = no_live.hosts(no_live.FLEET.read_text())
        for h in ("storage", "users", "controller", "mail", "alerts", "unlock", "git", "crash"):
            self.assertIn(f"{h}.commonty.org", real)

    def test_both_families_lead_nowhere(self):
        self.assertEqual(no_live.lines(["a.org"]), "0.0.0.0 a.org\n:: a.org\n")

    def test_every_job_with_the_code_takes_the_step_right_after_the_checkout(self):
        seen = 0
        for path in sorted((GITHUB / "workflows").glob("*.yml")):
            if path.name in NOT_TESTS:
                continue
            for name, job in jobs(path.read_text()).items():
                if (path.name, name) == (LIVE, LIVE_JOB):
                    continue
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

    def test_only_the_scheduled_restore_names_its_key_or_its_environment(self):
        named = [p.relative_to(GITHUB).as_posix() for p in sorted(GITHUB.rglob("*"))
                 if p.is_file() and p.suffix != ".pyc" and p != pathlib.Path(__file__).resolve()
                 and re.search(rf"{LIVE_KEY}|environment: *(name: *)?{LIVE[:-4]}\b|commonty-storage restore-test", p.read_text(errors="replace"))]
        self.assertEqual(named, [f"workflows/{LIVE}"])
        # nor does another take every secret at once
        for path in (GITHUB / "workflows").glob("*.yml"):
            self.assertNotRegex(path.read_text(), r"secrets: *inherit|toJSON\(secrets|secrets\[", path.name)

    def test_the_restore_runs_on_main_alone_and_never_for_a_change(self):
        text = (GITHUB / "workflows" / LIVE).read_text()
        self.assertEqual(re.findall(r"(?m)^  ([\w-]+):", triggers(text)), ["schedule", "workflow_dispatch"])
        self.assertIn("\npermissions: {}\n", text)
        all_jobs = jobs(text)
        self.assertEqual(set(all_jobs), {LIVE_JOB, "alert"})
        live = all_jobs[LIVE_JOB]
        self.assertIn("\n    if: github.repository == 'David-Bascom05/Commonty' && github.ref == 'refs/heads/main'\n", "\n" + live)
        self.assertIn("\n    environment: restore-test\n", live)
        self.assertRegex(live, r"\n    permissions:\n      contents: read\n    \S")
        # the key is given to the steps that need it, never to the whole job
        self.assertNotRegex(live, r"(?m)^    env:")
        for step in live.split("\n      - ")[1:]:
            if LIVE_KEY in step:
                self.assertNotIn("uses:", step)
        # nothing is kept from it, and it is not tried again
        code = "\n".join(l for l in live.splitlines() if not l.lstrip().startswith("#"))
        self.assertNotRegex(code, r"upload-artifact|cache|continue-on-error|\|\| true|for .* in|while |until ")

    def test_without_its_key_the_restore_is_skipped_and_says_why(self):
        steps = jobs((GITHUB / "workflows" / LIVE).read_text())[LIVE_JOB].split("\n      - ")[1:]
        self.assertIn("id: key\n", steps[0])
        for step in steps[1:]:
            self.assertIn("if: steps.key.outputs.set == 'true'\n", step)
        script = textwrap.dedent(steps[0].split("run: |\n")[1])
        for key, is_set in (("", False), ("a key", True)):
            with tempfile.TemporaryDirectory() as d:
                out, summary = pathlib.Path(d, "out"), pathlib.Path(d, "summary")
                out.touch(), summary.touch()
                ran = subprocess.run(["bash", "-e", "-c", script], text=True, capture_output=True,
                                     env={"PATH": os.environ["PATH"], LIVE_KEY: key, "GITHUB_OUTPUT": str(out), "GITHUB_STEP_SUMMARY": str(summary)})
                # never red for it
                self.assertEqual((ran.returncode, "set=true" in out.read_text()), (0, is_set), ran.stderr)
                for said in (ran.stdout, summary.read_text()):
                    self.assertEqual("not set up yet: " in said, not is_set)
                    self.assertNotIn("a key", said)

    def test_the_restore_s_alert_has_no_key_and_none_of_our_code(self):
        alert = jobs((GITHUB / "workflows" / LIVE).read_text())["alert"]
        self.assertIn("always() && !contains(fromJSON('[\"success\", \"skipped\"]'), needs.restore.result)", alert)
        self.assertNotRegex(alert, r"secrets\.|checkout|environment:")


if __name__ == "__main__":
    unittest.main()

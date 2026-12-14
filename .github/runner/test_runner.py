"""The KVM runner's guards: which jobs can reach it, and how it is run.

python3 -m unittest discover -s .github/runner -p 'test_*.py'
"""

import pathlib
import re
import subprocess
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
RUNNER = GITHUB / "runner"
WORKFLOWS = GITHUB / "workflows"
FORK_GUARD = "github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository"


def jobs(text):
    """Each job's id and its lines, from a workflow's `jobs:` block."""
    block = text.split("\njobs:\n", 1)[1]
    out = {}
    for part in re.split(r"\n(?=  [a-z][a-z0-9_-]*:\n)", "\n" + block):
        head = re.match(r"\s*([a-z][a-z0-9_-]*):\n", part)
        if head:
            out[head.group(1)] = part
    return out


def triggers(text):
    return text.split("\non:\n", 1)[1].split("\n\n", 1)[0]


class Workflows(unittest.TestCase):
    def test_only_own_branches_and_dispatches_reach_the_kvm_runner(self):
        reached = []
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            self.assertNotIn("pull_request_target", text, path.name)
            for job, body in jobs(text).items():
                if "kvm" not in body.split("runs-on:", 1)[-1].split("\n", 1)[0]:
                    continue
                reached.append(f"{path.name}:{job}")
                on = triggers(text)
                if "pull_request" in on or "push" in on:
                    self.assertIn(f"if: {FORK_GUARD}", body, f"{path.name}:{job} lacks the fork guard")
                else:
                    self.assertEqual(on.strip(), "workflow_dispatch:" + on.split("workflow_dispatch:", 1)[1], path.name)
        self.assertEqual(reached, ["check.yml:check", "vm.yml:vm"])

    def test_vm_required_fails_for_forks_and_for_anything_but_success(self):
        text = (WORKFLOWS / "vm.yml").read_text()
        required = jobs(text)["required"]
        self.assertIn("if: always()", required)
        self.assertIn("needs: [list, vm]", required)
        self.assertIn('test "$VM" = success', required)
        self.assertIn('test "$LIST" = success', required)
        self.assertIn('if [ "$FORK" = true ]', required)
        self.assertIn("runs-on: [self-hosted, linux, kvm]", jobs(text)["vm"])
        self.assertIn("max-parallel: 1", jobs(text)["vm"])

    def test_a_vm_test_is_never_advisory_or_inconclusive(self):
        for name in ["check.yml", "vm.yml"]:
            text = (WORKFLOWS / name).read_text().lower()
            for word in ["advisory", "inconclusive", "authenticamd", "rate limit", "throttled", "retry"]:
                self.assertNotIn(word, text, name)
        self.assertFalse((GITHUB / "run-check.sh").exists())


class Setup(unittest.TestCase):
    def test_scripts_parse(self):
        for name in ["setup.sh", "register", "clean"]:
            subprocess.run(["bash", "-n", str(RUNNER / name)], check=True)

    def test_the_unit_is_unprivileged_one_job_and_memory_bounded(self):
        unit = (RUNNER / "commonty-gh-runner.service").read_text()
        for line in ["User=gh-runner", "SupplementaryGroups=kvm", "MemorySwapMax=0", "NoNewPrivileges=yes",
                     "ExecStartPre=+/usr/local/lib/commonty-gh-runner/register", "Restart=always",
                     "KillMode=control-group", "ProtectProc=invisible"]:
            self.assertIn(f"\n{line}\n", unit)
        memory = re.search(r"\nMemoryMax=(\d+)G\n", unit)
        self.assertTrue(memory and int(memory.group(1)) <= 8, "MemoryMax missing or above 8G")
        register = (RUNNER / "register").read_text()
        self.assertIn("--ephemeral", register)
        self.assertIn("RUNNER_ALLOW_RUNASROOT=1 ./config.sh", register)
        self.assertIn("/usr/local/lib/commonty-gh-runner/clean", register)
        # no secret on a command line: the key goes to curl on stdin, the
        # registration token to config.sh in its environment
        self.assertIn("curl -fsS -X POST -H @-", register)
        self.assertIn("printf 'Authorization: Bearer %s\\n' \"$(<\"$key\")\"", register)
        self.assertNotIn("--token", register)
        self.assertNotRegex(register, r"\bcat\b")
        self.assertIn("ps -u gh-runner -o pid=", register)
        self.assertNotRegex(register, r"\bpkill\b|\bkillall\b")
        self.assertIn("--disableupdate", register)
        # the runner's directory is root's: jobs cannot change what runs next
        self.assertIn("dir=/opt/commonty-gh-runner", register)
        self.assertIn("\nWorkingDirectory=/opt/commonty-gh-runner\n", unit)
        self.assertNotRegex(unit, r"ReadWritePaths=.*/opt/commonty-gh-runner( |$)")
        clean = (RUNNER / "clean").read_text()
        self.assertIn("runuser -u gh-runner -- rm -rf /var/lib/gh-runner/work", clean)
        setup = (RUNNER / "setup.sh").read_text()
        self.assertIn('install -d -o root -g root -m 0755 "$dir"', setup)
        self.assertIn("is not a plain directory", setup)
        self.assertRegex(setup, r"\nsha256=[0-9a-f]{64}\n")
        self.assertIn("sha256sum -c", setup)
        self.assertIn("nix-daemon has no MemoryMax", setup)


if __name__ == "__main__":
    unittest.main()

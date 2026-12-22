"""The VM tests' workflows: GitHub's own runners, every test once, a failure fails.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import pathlib
import re
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
WORKFLOWS = GITHUB / "workflows"


def jobs(text):
    """Each job's id and its lines, from a workflow's `jobs:` block."""
    block = text.split("\njobs:\n", 1)[1]
    out = {}
    for part in re.split(r"\n(?=  [a-z][a-z0-9_-]*:\n)", "\n" + block):
        head = re.match(r"\s*([a-z][a-z0-9_-]*):\n", part)
        if head:
            out[head.group(1)] = part
    return out


class Workflows(unittest.TestCase):
    def test_no_workflow_runs_on_a_machine_of_our_own(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            # what a workflow does, not what its comments say
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            self.assertNotIn("pull_request_target", text, path.name)
            self.assertNotIn("self-hosted", text, path.name)
            self.assertNotIn("kvm\"]", text, path.name)

    def test_every_vm_test_runs_once_on_its_own_runner(self):
        vm = jobs((WORKFLOWS / "vm.yml").read_text())["vm"]
        self.assertIn("runs-on: ubuntu-24.04", vm)
        self.assertIn("fail-fast: false", vm)
        self.assertNotIn("max-parallel", vm)
        self.assertRegex(vm, r"\n    timeout-minutes: (\d+|\$\{\{ .* \d+ \|\| \d+ \}\})\n")
        self.assertIn("check: ${{ fromJSON(needs.list.outputs.checks) }}", vm)
        # KVM opened to the Nix build users, and Nix told it is there
        self.assertIn('KERNEL=="kvm"', vm)
        self.assertRegex(vm, r"system-features = .*\bkvm\b")
        self.assertRegex(vm, r"system-features = .*\bnixos-test\b")

    def test_vm_required_fails_for_anything_but_success(self):
        required = jobs((WORKFLOWS / "vm.yml").read_text())["vm-required"]
        self.assertIn("if: always()", required)
        self.assertIn("needs: [list, vm]", required)
        self.assertIn('test "$VM" = success', required)
        self.assertIn('test "$LIST" = success', required)

    def test_a_vm_test_is_never_advisory_retried_or_skipped(self):
        for name in ["check.yml", "vm.yml"]:
            text = (WORKFLOWS / name).read_text().lower()
            for word in ["advisory", "inconclusive", "retry", "continue-on-error", "--keep-going", "skip"]:
                self.assertNotIn(word, text, name)

    def test_only_main_saves_a_cache(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            for match in re.finditer(r"\n( *)- (?:if: (.*)\n\1  )?uses: actions/cache/save@", text):
                self.assertIn("github.ref == 'refs/heads/main'", match.group(2) or "", path.name)
            self.assertNotRegex(text, r"uses: actions/cache@", f"{path.name}: restore and save apart")


if __name__ == "__main__":
    unittest.main()

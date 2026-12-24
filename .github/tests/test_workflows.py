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
        js = jobs((WORKFLOWS / "vm.yml").read_text())
        job = js["vm"]
        self.assertIn("name: vm (${{ matrix.check }})", job)
        self.assertIn("runs-on: ubuntu-24.04", job)
        self.assertIn("fail-fast: false", job)
        self.assertIn("timeout-minutes: 150", job)
        # a bounded share of the account's twenty jobs, so the queue's other
        # workflows are not starved
        self.assertIn("max-parallel: 16\n", job)
        self.assertIn("max-parallel: 1\n", js["vm-windows"])
        self.assertIn("check: ${{ fromJSON(needs.changes.outputs.checks) }}", job)
        # nothing is planned first: the tests wait for seconds of work, no nix
        self.assertEqual(sorted(js), ["changes", "part-only", "passed", "times", "vm", "vm-required", "vm-windows"])
        self.assertIn("needs: changes\n", job)
        self.assertNotIn("nix", js["changes"].replace("tests/default.nix", ""))
        # KVM opened to the Nix build users, and Nix told it is there
        # (Nix is set up by vm-kind, the machine by vm-test)
        action = "".join((GITHUB / f"actions/{a}/action.yml").read_text() for a in ("vm-kind", "vm-test"))
        self.assertIn('KERNEL=="kvm"', action)
        self.assertRegex(action, r"system-features = .*\bkvm\b")
        self.assertRegex(action, r"system-features = .*\bnixos-test\b")

    def test_vm_required_fails_for_anything_but_success(self):
        required = jobs((WORKFLOWS / "vm.yml").read_text())["vm-required"]
        self.assertIn("if: always()", required)
        self.assertIn("needs: [changes, vm]", required)
        self.assertIn('test "$CHANGES" = success', required)
        # only a change no VM test reads passes without them
        self.assertIn('if [ "$NEEDED" != true ]; then', required)
        self.assertIn('test "$VM" = success', required)

    # The Windows guest tests run in a job of their own that vm-required does
    # not wait for, until their guest stops hanging in its firmware on
    # GitHub's Xeon 6975P-C runners; every other VM test gates
    def test_only_the_windows_guest_tests_stand_outside_vm_required(self):
        text = (WORKFLOWS / "vm.yml").read_text()
        js = jobs(text)
        self.assertIn("check: ${{ fromJSON(needs.changes.outputs.windows) }}", js["vm-windows"])
        self.assertNotIn("vm-windows", js["vm-required"])
        self.assertIn("if: needs.changes.outputs.vm == 'true' && !startsWith(github.ref, 'refs/heads/queue/')\n",
                      js["vm-windows"])
        # the same machine, KVM and steps as the gating jobs: one action
        for name in ("vm", "vm-windows"):
            self.assertEqual(js[name].count("uses: ./.github/actions/vm-test"), 1, name)
            # but the one that shuts the live hosts out (test_no_live.py)
            steps = js[name].split("steps:")[1].replace("run: python3 .github/no_live.py", "")
            # and the empty step whose name records what was tested (test_passed.py)
            steps = steps.replace('run: "true"', "")
            self.assertNotIn("run:", steps, name)

    # A merge queue means one pull request gets runs (David, 2026-12-22):
    # pushing to a pull request, draft or ready, starts no test. The heavy
    # workflows run for the queue's dispatches, main, schedules and by hand,
    # never on pull_request (docs/design/ci.md, Merge queue). Only the label's
    # workflow listens to pull requests, and it only starts the queue
    def test_no_test_workflow_runs_on_a_pull_request(self):
        listening = []
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            on = text.split("\non:\n", 1)[1].split("\n\n", 1)[0]
            if re.search(r"^  pull_request", on, re.M):
                listening.append(path.name)
        self.assertEqual(listening, ["queue-label.yml"])
        label = (WORKFLOWS / "queue-label.yml").read_text()
        self.assertIn("types: [labeled]", label)
        self.assertNotIn("actions/checkout", label)

    # every workflow the queue gates on carries its base in the run name the
    # queue checks, and os.yml runs the workflows' and the queue's own tests,
    # once a queue run and on every change
    def test_the_gated_workflows_name_their_base_and_run_the_rules(self):
        for name in ["app.yml", "os.yml", "proofs.yml", "deps.yml", "storage.yml", "vm.yml"]:
            text = (WORKFLOWS / name).read_text()
            self.assertIn("run-name: ${{ inputs.base && format('{0} queue/base {1}', github.workflow, inputs.base) || '' }}", text, name)
            self.assertNotIn("draft", text, name)
        checks = jobs((WORKFLOWS / "os.yml").read_text())["checks"]
        self.assertNotIn("\n    if:", checks)
        self.assertIn("python3 -B -m unittest discover -s .github/tests -p 'test_*.py'", checks)
        self.assertIn(".#checks.x86_64-linux.merge-queue", checks)
        # once: no other workflow runs them again
        for path in sorted(WORKFLOWS.glob("*.yml")):
            # what a workflow does, not what its comments say
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            self.assertEqual(text.count("discover -s .github/tests"), 1 if path.name == "os.yml" else 0, path.name)
            self.assertNotRegex(text, r"\.github/tests/test_\w+\.py|bash tests/ci/queue\.sh", path.name)

    def test_what_a_dispatch_by_hand_asks_for_is_not_asked_of_the_queue(self):
        # the queue dispatches too, with a base: storage's readiness step,
        # made to fail while gaps are declared, took #363 out (2026-12-22)
        for name in ("app", "os", "proofs", "deps", "storage", "vm"):
            for line in (WORKFLOWS / f"{name}.yml").read_text().splitlines():
                if re.match(r"\s*(- )?if:.*workflow_dispatch", line):
                    self.assertIn("inputs.base", line, f"{name}.yml: {line.strip()}")

    def test_a_vm_test_is_never_advisory_or_retried(self):
        action = (GITHUB / "actions/vm-test/action.yml").read_text()
        for name, text in [("check.yml", (WORKFLOWS / "check.yml").read_text()), ("action.yml", action),
                           ("vm.yml", (WORKFLOWS / "vm.yml").read_text())]:
            # the Windows guest tests alone may fail without failing the run
            if name == "vm.yml":
                self.assertIn("continue-on-error: true", jobs(text)["vm-windows"])
                text = text.replace(jobs(text)["vm-windows"], "")
            text = text.lower()
            for word in ["advisory", "inconclusive", "retry", "continue-on-error", "--keep-going"]:
                self.assertNotIn(word, text, name)
        for text in (action, (WORKFLOWS / "check.yml").read_text()):
            self.assertNotIn("skip", text.lower())

    # A VM test does not run on one ground only (actions/vm-test,
    # test_vm_plan.py): its derivation is the one at main's head
    def test_what_may_leave_a_vm_test_out(self):
        js = jobs((WORKFLOWS / "vm.yml").read_text())
        # only a queue run with main's own .github compares with main
        self.assertIn('if [ "$QUEUE" = true ]; then\n            git fetch -q origin main\n            '
                      'if git diff --quiet origin/main HEAD -- .github; then', js["changes"])
        self.assertIn("startsWith(github.ref, 'refs/heads/queue/')", js["changes"])
        self.assertIn("base: ${{ needs.changes.outputs.base }}", js["vm"])
        self.assertNotIn("base:", js["vm-windows"].split("steps:")[1])

    def test_the_changes_code_holds_no_token(self):
        js = jobs((WORKFLOWS / "vm.yml").read_text())
        # the times job holds one, reads GitHub and checks nothing out
        self.assertNotIn("checkout", js["times"])
        self.assertNotRegex(js["times"], r": write\b")
        for name in ("changes", "vm", "vm-windows"):
            self.assertNotIn("GH_TOKEN", js[name], name)
            self.assertNotIn("github.token", js[name], name)
            self.assertNotRegex(js[name], r": write\b", name)
        # the one job with a token reads the run's jobs and checks nothing out
        self.assertNotIn("checkout", js["vm-required"])
        self.assertNotIn("GH_TOKEN", (GITHUB / "actions/vm-test/action.yml").read_text())
        for name, job in js.items():
            self.assertNotRegex(job, r"persist-credentials: true", name)

    # nothing signs or stores what passed: no queue run reads anything a run
    # wrote (the releases' own workflow apart)
    def test_no_test_workflow_signs_anything(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            if path.name == "release.yml":
                continue
            for name, job in jobs(path.read_text()).items():
                self.assertNotIn("id-token: write", job, (path.name, name))
                self.assertNotIn("attestations: ", job, (path.name, name))

    # David, 2026-12-22: main runs no CI, and there is no nightly run
    def test_the_vm_tests_run_on_dispatch_alone(self):
        text = (WORKFLOWS / "vm.yml").read_text()
        triggers = text[text.index("\non:\n"):text.index("\npermissions:")]
        self.assertEqual(re.findall(r"(?m)^  ([\w-]+):", triggers), ["workflow_dispatch"])
        self.assertNotIn("nightly-failed", jobs(text))

    # needs.<job> of a job not named in needs is empty, silently
    def test_every_job_names_the_jobs_it_reads(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            for name, job in jobs(path.read_text()).items():
                line = re.search(r"(?m)^    needs: *(.+)$", job)
                named = set(re.findall(r"[\w-]+", line.group(1))) if line else set()
                self.assertEqual(set(re.findall(r"needs\.([\w-]+)\.", job)) - named, set(), (path.name, name))

    def test_only_main_saves_a_cache(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            for match in re.finditer(r"\n( *)- (?:if: (.*)\n\1  )?uses: actions/cache/save@", text):
                self.assertIn("github.ref == 'refs/heads/main'", match.group(2) or "", path.name)
            self.assertNotRegex(text, r"uses: actions/cache@", f"{path.name}: restore and save apart")


def triggers(text):
    """The workflow's `on:` block"""
    block = text.split("\non:\n", 1)[1]
    return block[:re.search(r"\n[a-z]", block).start()]


# main's own runs build the caches and test nothing; a full run by hand (a
# dispatch on main with no base, for the release gate) tests everything
NOT_CACHE_BUILD = "!(github.ref == 'refs/heads/main' && (github.event_name != 'workflow_dispatch' || inputs.base != ''))"


class CiWindows(unittest.TestCase):
    def test_os_checks_core_ci_for_windows_when_the_change_reaches_it(self):
        js = jobs((WORKFLOWS / "os.yml").read_text())
        job = js["ci-windows"]
        self.assertIn("if: needs.changes.outputs.ci_windows == 'true'", job)
        self.assertIn("targets: x86_64-pc-windows-gnu", job)
        for crate in ("commonty-ci-executor", "commonty-ci-client", "commonty-ci-core", "commonty-ci-workflow"):
            self.assertIn(f"-p {crate}", job)
        self.assertIn("cargo check --locked --target x86_64-pc-windows-gnu", job)
        # the gate counts it; a skip passes as for the other jobs
        self.assertIn("needs: [changes, boxes, cargo-nix, checks, rust-checks, ci-windows]", js["os-required"])
        self.assertIn("ci_windows: ${{ steps.changes.outputs.ci_windows == 'true' && "
                      "needs.passed.outputs.ci_windows != 'true' }}", js["changes"])


class MainRunsNoCI(unittest.TestCase):
    """Main runs no CI, only CD (David, 2026-12-22): the merge queue tested
    the tree main becomes, and main builds only the caches its runs read
    (docs/design/ci.md)"""

    def text(self, name):
        return (WORKFLOWS / name).read_text()

    def test_only_cache_builds_and_the_vm_session_run_on_a_push_to_main(self):
        on_main = {p.name for p in WORKFLOWS.glob("*.yml")
                   if re.search(r"push:\n\s+branches: \[main\]", triggers(p.read_text()))}
        # vm.yml is another session's to change (docs/design/ci.md); release.yml is CD
        self.assertLessEqual(on_main - {"vm.yml"}, {"app.yml", "storage.yml", "proofs.yml", "release.yml"})
        for name in ("os.yml", "deps.yml"):
            self.assertNotIn("push:", triggers(self.text(name)), name)

    def test_the_queue_asks_main_for_its_cache_builds_only(self):
        queue = (GITHUB / "queue.py").read_text()
        caches = set(re.findall(r'"([a-z]+\.yml)"', re.search(r"^CACHES = \(([^)]*)\)", queue, re.M).group(1)))
        self.assertEqual(caches, {"app.yml", "storage.yml", "proofs.yml"})
        self.assertIn("self.dispatch(cur, BASE, start, CACHES)", queue)

    def test_every_gated_workflow_refuses_a_base_that_is_not_a_full_commit_id(self):
        for wf in ("app.yml", "os.yml", "proofs.yml", "deps.yml", "storage.yml", "vm.yml"):
            text = self.text(wf)
            self.assertIn("- name: The base, a full commit id or none", text, wf)
            self.assertIn("! [[ \"$BASE_IN\" =~ ^[0-9a-f]{40}$ ]]", text, wf)
        import subprocess
        for base, ok in (("", True), ("a" * 40, True), ("main", False), ("a" * 12, False), ("A" * 40, False),
                         ("a" * 40 + "\nx", False)):
            r = subprocess.run(["bash", "-c", "if [ -n \"$BASE_IN\" ] && ! [[ \"$BASE_IN\" =~ ^[0-9a-f]{40}$ ]]; then exit 1; fi"],
                               env={"BASE_IN": base, "PATH": "/usr/bin:/bin"})
            self.assertEqual(r.returncode == 0, ok, base)

    def test_app_runs_no_test_on_main(self):
        app = self.text("app.yml")
        js = jobs(app)
        for job in ("linux", "walk", "platforms"):
            self.assertIn("MODE: ${{ (github.ref == 'refs/heads/main' && (github.event_name != 'workflow_dispatch' || inputs.base != '')) && 'cache' || 'test' }}", js[job], job)
        for job in ("linux", "platforms"):
            self.assertIn("NORUN: ${{ (github.ref == 'refs/heads/main' && (github.event_name != 'workflow_dispatch' || inputs.base != '')) && '--no-run' || '' }}", js[job], job)
        # clippy builds for the cache on main, its findings fail only a queue run
        for job in ("linux", "platforms", "android"):
            self.assertIn("DENY: ${{ (github.ref == 'refs/heads/main' && (github.event_name != 'workflow_dispatch' || inputs.base != '')) && '' || '-D warnings' }}", js[job], job)
            self.assertNotIn("-- -D warnings", js[job], job)
        self.assertIn('"$TESTS")"', js["changes"], "the walk on main")
        self.assertIn(NOT_CACHE_BUILD, js["linux-clean"])
        # a run on main proves nothing: it tested nothing
        for step in re.findall(r"- name: proven [a-z]+\n\s+if: ([^\n]+)", js["app-required"]):
            self.assertTrue(step.startswith("github.ref != 'refs/heads/main' && "), step)
        self.assertEqual(len(re.findall(r"- name: proven ", js["app-required"])), 4)
        for check in ("One of each Linux package", "The oldest macOS it runs on"):
            step = js["bundle"][js["bundle"].index(check):][:300]
            self.assertIn(NOT_CACHE_BUILD, step, check)

    def test_storage_and_proofs_check_nothing_on_main(self):
        storage, proofs = jobs(self.text("storage.yml")), jobs(self.text("proofs.yml"))
        for job in ("coverage", "tests", "storage-required"):
            self.assertIn(NOT_CACHE_BUILD, storage[job].split("\n", 3)[1] + storage[job].split("\n", 3)[2], job)
        self.assertIn(NOT_CACHE_BUILD, proofs["current"])
        self.assertIn(NOT_CACHE_BUILD, proofs["proofs-required"])
        for job in ("models", "code"):
            audit = proofs[job][proofs[job].index("- name: Axioms audit"):][:200]
            self.assertIn(f"if: ${{{{ {NOT_CACHE_BUILD} }}}}", audit, job)

    def test_main_builds_a_cache_only_when_its_key_is_new(self):
        action = (GITHUB / "actions/cargo-cache/action.yml").read_text()
        self.assertNotIn("GITHUB_SHA", action, "a cache keyed on the commit is saved on every merge")
        self.assertIn("lookup-only: true", action)
        self.assertIn("CARGO_CACHE_FRESH=true", action)
        self.assertIn("env.CARGO_CACHE_FRESH != 'true'", action[action.rindex("- if:", 0, action.index("uses: actions/cache/save@")):action.index("uses: actions/cache/save@")])
        js = jobs(self.text("app.yml"))
        for job in ("linux", "platforms", "android"):
            steps = js[job][js[job].index("uses: ./.github/actions/cargo-cache"):]
            for step in re.split(r"\n(?=      - )", steps)[1:]:
                if "./.github/actions/cargo-cache" in step:
                    continue
                self.assertIn("env.CARGO_CACHE_FRESH != 'true'", step, f"{job}: {step.splitlines()[0]}")
        storage = jobs(self.text("storage.yml"))
        self.assertIn("lookup-only: true", storage["cache-lookup"])
        self.assertIn("needs.cache-lookup.outputs.hit != 'true'", storage["cache"])
        self.assertIn("save-if: false", storage["tests"])

    def test_the_release_restores_no_cache(self):
        # what a release builds comes from its commit alone: never a cache a
        # queue branch or anybody else could have written
        release = self.text("release.yml")
        for marker in ("actions/cache", "cargo-cache", "rust-cache", "cache-nix", "magic-nix-cache"):
            self.assertNotIn(marker, release)


class App(unittest.TestCase):
    """The app's run fast (docs/design/ci.md, The app's run)"""

    def setUp(self):
        self.jobs = jobs((WORKFLOWS / "app.yml").read_text())

    def test_the_tested_builds_unify_features_and_the_shipped_ones_do_not(self):
        for job in ("linux", "walk", "platforms", "platforms-lint", "android"):
            body = self.jobs[job]
            self.assertIn("uses: ./.github/actions/cargo-unify", body, job)
            # before the cache, whose key names the cargo that built it
            self.assertLess(body.index("actions/cargo-unify"), body.index("actions/cargo-cache"), job)
        self.assertNotIn("cargo-unify", self.jobs["bundle"])
        action = (GITHUB / "actions" / "cargo-unify" / "action.yml").read_text()
        self.assertRegex(action, r"NIGHTLY: nightly-\d{4}-\d\d-\d\d\n")
        # these would change what rustc and build scripts see
        for switch in ("RUSTC_BOOTSTRAP", "rustup default", "rustup override"):
            self.assertNotIn(switch, action)
        # and this only says again what the job installed: without it rustc goes
        # by the rust-toolchain.toml in a crate's own folder
        said = re.findall(r"RUSTUP_TOOLCHAIN=(.*?)\" >>", action)
        self.assertEqual(said, ["$(rustup show active-toolchain | cut -d' ' -f1)"])

    def test_every_tested_system_starts_at_once(self):
        for job in ("linux", "walk", "android", "platforms-lint"):
            self.assertRegex(self.jobs[job], r"\n    needs: changes\n", job)
        for job in ("platforms", "mac-window"):
            self.assertRegex(self.jobs[job], r"\n    needs: \[changes(, mac-window)?\]\n", job)

    def test_a_failed_job_stops_the_others_from_a_job_that_builds_nothing(self):
        stop = self.jobs["stop"]
        self.assertIn("\n    needs: changes\n", stop)
        self.assertIn("\n    if: github.ref != 'refs/heads/main' && !(inputs.keep_going && !startsWith(github.ref, 'refs/heads/queue/'))\n", stop)
        # keep_going is a choice for runs by hand: the queue never sends it
        app = (WORKFLOWS / "app.yml").read_text()
        self.assertIn("      keep_going:\n", app)
        self.assertIn("        default: false\n", app[app.index("      keep_going:\n"):])
        self.assertNotIn("keep_going", (GITHUB / "queue.py").read_text())
        self.assertIn("run: python3 -B .github/stop.py", stop)
        self.assertNotIn("cargo-cache", stop)
        self.assertNotIn("cargo build", stop)

    def test_what_is_built_is_saved_before_the_tests(self):
        for job, tests in (("linux", "- name: Tests, the units tested"), ("platforms", "- name: Tests\n")):
            body = self.jobs[job]
            save = body.index("save: true")
            self.assertLess(body.index("- name: The tests, built"), save, job)
            self.assertLess(save, body.index(tests), job)

    def test_no_bundle_cache_is_kept(self):
        self.assertNotIn("cargo-cache", self.jobs["bundle"])

    def test_the_walk_builds_what_linux_saved(self):
        for job in ("linux", "walk", "platforms"):
            self.assertIn('bash "$GITHUB_WORKSPACE/.github/app-build.sh"', self.jobs[job])
            self.assertNotIn("cargo build", self.jobs[job])

    def test_the_lint_reads_the_tests_cache_and_saves_none(self):
        self.assertRegex(self.jobs["platforms-lint"], r"save: true\n          keep: false")
        self.assertIn("needs.platforms-lint.result", self.jobs["app-required"])

    def test_a_replaced_cache_goes_as_soon_as_its_job_ends_and_only_on_main(self):
        for job, need in (("caches-linux", "linux"), ("caches-android", "android")):
            self.assertIn(f"needs: [{need}]", self.jobs[job])
            self.assertIn("github.ref == 'refs/heads/main'", self.jobs[job])
        writers = sorted(j for j, body in self.jobs.items() if "actions: write" in body)
        self.assertEqual(writers, ["caches", "caches-android", "caches-linux", "stop"])


class Advisory(unittest.TestCase):
    """Jobs with continue-on-error fail without failing their run; GitHub's
    job data does not say which, so gate.py lists them (ADVISORY) and the
    merge queue never takes a pull request out for one"""

    def constant(self, path, name):
        import ast
        for node in ast.parse((GITHUB / path).read_text()).body:
            if isinstance(node, ast.Assign) and getattr(node.targets[0], "id", None) == name:
                return ast.literal_eval(node.value)
        raise AssertionError(f"{path} has no {name}")

    def test_the_queue_knows_every_job_level_continue_on_error(self):
        found = {}
        for path in sorted(WORKFLOWS.glob("*.yml")):
            for job, lines in jobs(path.read_text()).items():
                if re.search(r"^    continue-on-error:\s*(true|\$\{\{)", lines, re.M):
                    found.setdefault(path.name, []).append(job)
        listed = self.constant("release/gate.py", "ADVISORY")
        self.assertEqual({k: sorted(v) for k, v in found.items()}, {k: sorted(v) for k, v in listed.items()})

    def test_both_release_gates_leave_out_the_same_advisory_jobs(self):
        # the CLI gate's list, as Rust writes it: ("vm.yml", &["vm-windows"])
        rust = (GITHUB.parent / "core/cli/src/releases/checks.rs").read_text()
        for wf, names in self.constant("release/gate.py", "ADVISORY").items():
            self.assertIn(f'("{wf}", &[{", ".join(chr(34) + n + chr(34) for n in names)}])', rust)


class Skipped(unittest.TestCase):
    """GitHub skips a job whose condition names no status function when any job
    before it was skipped, however far back. linux-clean (needs bundle, needs
    platforms, needs the skipped mac-window) never ran that way, and the gate
    was red with every test passed (#350, 2026-12-23)."""

    def jobs(self, text):
        body = text[text.index("\njobs:\n") + 7:]
        parts = re.split(r"(?m)^  ([\w-]+):\n", body)[1:]
        out = {}
        for name, job in zip(parts[::2], parts[1::2]):
            needs = re.search(r"(?m)^    needs: *(.+)$", job)
            cond = re.search(r"(?m)^    if: *((?:.|\n)*?)(?=\n    [\w-]+:|\n      -|\Z)", job)
            out[name] = (re.findall(r"[\w-]+", needs.group(1)) if needs else [], cond.group(1) if cond else None)
        return out

    def silent(self, jobs):
        def before(name, seen):
            for n in jobs[name][0]:
                if n not in seen:
                    seen.add(n)
                    before(n, seen)
            return seen
        for name, (needs, cond) in jobs.items():
            if needs and not re.search(r"(always|cancelled|failure|success)\(\)", cond or ""):
                yield from ((name, far) for far in sorted(before(name, set()) - set(needs)) if jobs[far][1])

    def test_no_job_is_skipped_for_one_further_back_than_it_names(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            self.assertEqual(list(self.silent(self.jobs(path.read_text()))), [], path.name)

    def test_the_rule_sees_the_case_it_is_for(self):
        text = """
jobs:
  window:
    if: false
    steps: []
  platforms:
    needs: [window]
    if: ${{ !cancelled() }}
    steps: []
  clean:
    needs: [platforms]
    steps: []
"""
        self.assertEqual(list(self.silent(self.jobs(text))), [("clean", "window")])


class Macs(unittest.TestCase):
    """The Macs are scarce (docs/design/ci.md): main asks for none on a tree
    the queue proved, and the daily run refreshes them"""

    def setUp(self):
        self.text = (WORKFLOWS / "app.yml").read_text()
        self.jobs = jobs(self.text)

    def systems(self, **env):
        import os
        import subprocess
        import tempfile
        step = self.jobs["changes"]
        body = step[step.index("      - id: bundles"):]
        body = body[body.index("        run: |\n") + len("        run: |\n"):]
        body = body[:body.index("\n      #")]
        script = "\n".join(line[10:] for line in body.splitlines())
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "output")
            open(out, "w").close()
            subprocess.run(["bash", "-c", script], env={"PATH": os.environ["PATH"], "GITHUB_OUTPUT": out, **env},
                           check=True, capture_output=True)
            with open(out) as f:
                return dict(line.split("=", 1) for line in f.read().split())

    def test_a_proven_tree_on_main_asks_for_no_mac(self):
        got = self.systems(ALL="true", MAIN_PROVEN="true")
        self.assertNotIn("macos", got["bundles"] + got["platform_os"])
        self.assertIn("windows-latest", got["platform_os"])
        self.assertIn("linux-x86_64", got["bundles"])

    def test_a_push_to_main_of_an_unproven_tree_keeps_both_macs(self):
        # a merge the queue did not test (by hand, past it) runs its Macs on main
        got = self.systems(ALL="true", MAIN_PROVEN="false")
        self.assertIn('"os":"macos-latest","platform":"darwin-aarch64"', got["bundles"])
        self.assertIn('"os":"macos-15-intel","platform":"darwin-x86_64"', got["bundles"])
        self.assertEqual(got["platform_os"], '["windows-latest","macos-latest","macos-15-intel"]')

    def test_everything_else_keeps_every_mac(self):
        got = self.systems(ALL="true", MAIN_PROVEN="false")
        for mac in ("macos-latest", "macos-15-intel"):
            self.assertIn(mac, got["bundles"])
            self.assertIn(mac, got["platform_os"])
        got = self.systems(ALL="false", MAIN_PROVEN="false")
        self.assertEqual(got["bundles"], '[{"os":"ubuntu-24.04","platform":"linux-x86_64"}]')
        self.assertIn("macos-latest", got["platform_os"])

    def test_only_a_push_to_main_of_a_proven_tree_skips_them(self):
        self.assertIn("MAIN_PROVEN: ${{ github.event_name == 'push' && github.ref == 'refs/heads/main' && "
                      "steps.proven.outputs.platforms_proven == 'true' }}", self.text)

    def test_the_daily_refresh_is_outside_the_release_window_and_waits_for_the_queue(self):
        cron = re.search(r'schedule:\n\s+- cron: "(\d+) (\d+) \* \* \*"', self.text)
        minute = int(cron.group(2)) * 60 + int(cron.group(1))
        self.assertFalse(4 * 60 + 15 <= minute <= 7 * 60 + 15, "inside the 04:15 to 07:15 release window")
        for job in ("platforms", "bundle"):
            self.assertRegex(self.jobs[job], r"needs: \[[^\]]*mac-window")
            self.assertIn("needs.mac-window.result != 'failure'", self.jobs[job])
        self.assertIn('startswith("queue/")', self.jobs["mac-window"])

    def test_a_failed_daily_refresh_says_so_at_once(self):
        job = self.jobs["refresh-failed"]
        self.assertIn("github.event_name == 'schedule'", job)
        self.assertIn("needs.app-required.result != 'success'", job)
        self.assertIn("issues: write", job)
        self.assertIn("gh issue create", job)


class Folders(unittest.TestCase):
    """A job that works in a folder of its own names the repository's scripts by $GITHUB_WORKSPACE."""

    RELATIVE = re.compile(r"""(?:^|[\s;(])(?:python3?|bash|sh|"\$PY")(?: -\S+)* \.github/""", re.M)

    def lost(self, text):
        out = []
        for name, job in jobs(text).items():
            head, *steps = re.split(r"\n      - ", job)
            if not re.search(r"defaults:\n\s+run:\n(?:\s+shell:.*\n)?\s+working-directory: ", head):
                continue
            for step in steps:
                code = "\n".join(l for l in step.splitlines() if not l.lstrip().startswith("#"))
                if "working-directory: ${{ github.workspace }}" not in code and self.RELATIVE.search(code):
                    out.append(name)
        return out

    def test_no_script_is_looked_for_in_the_jobs_own_folder(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            self.assertEqual(self.lost(path.read_text()), [], path.name)

    def test_the_rule_sees_the_case_it_is_for(self):
        text = (WORKFLOWS / "app.yml").read_text()
        whole = 'python3 -B "$GITHUB_WORKSPACE/.github/test-run.py"'
        self.assertIn(whole, text)
        self.assertEqual(self.lost(text.replace(whole, "python3 -B .github/test-run.py")), ["linux"])


if __name__ == "__main__":
    unittest.main()

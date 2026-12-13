import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("ci_runner", HERE / "run.py")
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


class DependencyGuardTests(unittest.TestCase):
    def check(self, value):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "closure.json"
            path.write_text(json.dumps(value))
            return subprocess.run([str(HERE / ".lake/build/bin/closure-guard"), str(path)], capture_output=True).returncode

    def test_transitive_dependencies_are_all_required(self):
        value = {"roots":["source"],"nodes":[{"path":"source","references":["tool"]},{"path":"tool","references":["library"]},{"path":"library","references":[]}]}
        self.assertEqual(self.check(value), 0)
        value["nodes"].pop()
        self.assertNotEqual(self.check(value), 0)

    def test_missing_root_and_duplicate_node_fail(self):
        self.assertNotEqual(self.check({"roots":["source"],"nodes":[{"path":"other","references":[]}]}), 0)
        node = {"path":"source","references":[]}
        self.assertNotEqual(self.check({"roots":["source"],"nodes":[node,node]}), 0)

    def test_undeclared_sources_cannot_enter_snapshot(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, target = root / "source", root / "target"
            source.mkdir(); target.mkdir()
            (source / "declared").write_text("yes")
            (source / "undeclared").write_text("no")
            runner.snapshot(source,["declared"],target)
            self.assertEqual(sorted(p.name for p in target.iterdir()),["declared"])
            (source / "escape").symlink_to(root / "secret")
            with self.assertRaises(ValueError): runner.snapshot(source,["escape"],target)
            with self.assertRaises(ValueError): runner.snapshot(source,["../secret"],target)

    def test_changed_spec_requires_explicit_policy_review(self):
        with tempfile.TemporaryDirectory() as directory:
            source=Path(directory);specification=source/'spec.md'
            specification.write_text('ninety days')
            policy={'specifications':{'spec.md':runner.sha(specification.read_bytes())}}
            runner.verify_specifications(source,policy)
            specification.write_text('zero days')
            with self.assertRaisesRegex(ValueError,'differs from installed reviewed policy'):
                runner.verify_specifications(source,policy)

    def test_removed_assertion_with_same_test_name_requires_oracle_review(self):
        with tempfile.TemporaryDirectory() as directory:
            source=Path(directory);catalogue=source/'.github/storage/requirements.json'
            catalogue.parent.mkdir(parents=True)
            catalogue.write_text(json.dumps({'requirements':[{'implementation_checks':[{'path':'required.rs'}]}]}))
            test=source/'required.rs';test.write_text('#[test] fn protects_data() { assert!(protected()); }')
            policy={'oracles':runner.oracle_sources(source)};runner.verify_oracles(source,policy)
            test.write_text('#[test] fn protects_data() {}')
            with self.assertRaisesRegex(ValueError,'required test oracle differs'):
                runner.verify_oracles(source,policy)

    def test_network_transport_helper_changes_require_oracle_review(self):
        for directory in ('core/network/tests','core/transport/tests'):
            with self.subTest(directory=directory), tempfile.TemporaryDirectory() as temporary:
                source=Path(temporary);catalogue=source/'.github/storage/requirements.json'
                catalogue.parent.mkdir(parents=True)
                catalogue.write_text(json.dumps({'requirements':[{'implementation_checks':[]}]}))
                helper=source/directory/'support'/'fixture.rs';helper.parent.mkdir(parents=True)
                helper.write_text('assert!(connection_budget_is_held());')
                policy={'oracles':runner.oracle_sources(source)}
                helper.write_text('/* weakened helper */')
                with self.assertRaisesRegex(ValueError,'required test oracle differs'):
                    runner.verify_oracles(source,policy)

    def test_nix_string_does_not_interpolate_candidate_text(self):
        self.assertIn(r'\${',runner.nix_string('${builtins.readFile "/secret"}'))


if __name__ == "__main__": unittest.main()

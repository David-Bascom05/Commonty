import copy
from pathlib import Path
import tempfile
import unittest

import coverage


class CoverageTests(unittest.TestCase):
    def setUp(self):
        self.catalogue = coverage.read_json(Path(__file__).with_name("requirements.json"))

    def test_current_catalogue_is_valid(self):
        errors, _ = coverage.validate(self.catalogue)
        self.assertEqual(errors, [])

    def test_explicit_gap_remains_blocking_with_complete_mapping(self):
        self.catalogue["requirements"][0]["gaps"] = ["required validation missing"]
        errors, gaps = coverage.validate(self.catalogue)
        self.assertEqual(errors, [])
        self.assertIn("home-loss: required validation missing", gaps)

    def test_dropped_obligation_is_an_error(self):
        self.catalogue["requirements"].pop()
        errors, _ = coverage.validate(self.catalogue)
        self.assertTrue(any("missing required" in error for error in errors))

    def test_duplicate_does_not_replace_missing_obligation(self):
        self.catalogue["requirements"][-1] = copy.deepcopy(self.catalogue["requirements"][0])
        errors, _ = coverage.validate(self.catalogue)
        self.assertTrue(any("duplicate requirement" in error for error in errors))
        self.assertTrue(any("missing required" in error for error in errors))

    def test_removing_gap_text_cannot_complete_empty_mapping(self):
        for row in self.catalogue["requirements"]:
            row["gaps"] = []
            row["proofs"] = []
            row["implementation_checks"] = []
        errors, gaps = coverage.validate(self.catalogue)
        self.assertEqual(errors, [])
        self.assertEqual(len(gaps), 2 * len(coverage.REQUIREMENTS))

    def test_nonexistent_or_external_evidence_paths_rejected(self):
        for path in ("/etc/passwd", "../../Cargo.toml", "not-a-real-proof.lean"):
            with self.subTest(path=path):
                self.catalogue["requirements"][0]["proofs"] = [{"id": "claim", "path": path}]
                errors, _ = coverage.validate(self.catalogue)
                self.assertTrue(any("proofs file is missing" in error for error in errors))

    def test_mapped_names_must_be_declared_in_their_files(self):
        cases = (
            ("implementation_checks", "renamed_or_deleted_test", "core/storage/store/src/retention_lifecycle.rs"),
            ("implementation_checks", "read_bounded", "core/storage/store/src/retention_lifecycle.rs"),
            ("proofs", "StorageCore.retention.no_such_spec", "proofs/code/core-lean/CoreProofs/Retention.lean"),
            ("implementation_checks", "storage-boxes", "tests/storage/retention.py"),
        )
        for field, name, path in cases:
            with self.subTest(name=name):
                catalogue = copy.deepcopy(self.catalogue)
                catalogue["requirements"][0][field].append({"id": name, "path": path})
                errors, _ = coverage.validate(catalogue)
                self.assertTrue(any(f"{name} is not declared" in error for error in errors), errors)

    def test_candidate_cannot_claim_pass_in_a_declaration(self):
        self.catalogue["requirements"][0]["passed"] = True
        errors, _ = coverage.validate(self.catalogue)
        self.assertTrue(errors)

    def test_duplicate_json_keys_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "catalogue.json"
            path.write_text('{"schema":1,"schema":2}')
            with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
                coverage.read_json(path)

    def test_bad_types_fail_closed(self):
        for field, value in (("id", []), ("gaps", {}), ("proofs", True), ("assumptions", "none")):
            with self.subTest(field=field):
                catalogue = copy.deepcopy(self.catalogue)
                catalogue["requirements"][0][field] = value
                errors, _ = coverage.validate(catalogue)
                self.assertTrue(errors)


if __name__ == "__main__":
    unittest.main()

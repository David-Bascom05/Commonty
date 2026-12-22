import importlib.util
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("check_source", Path(__file__).with_name("check-source.py"))
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)


class SourceFreshness(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.source = self.root / "core/test/src"
        self.source.mkdir(parents=True)
        (self.source / "lib.rs").write_text("pub fn example() {}\n")
        self.manifest = self.root / "proofs/code/test-lean/SOURCE_HASHES"
        self.manifest.parent.mkdir(parents=True)
        self.manifest.write_text(checker.source_manifest(self.root, "core/test/src"))

    def errors(self):
        return checker.check(self.root, (("test-lean", "core/test/src"),))

    def test_identical_source_passes_without_git_history(self):
        self.assertEqual(self.errors(), [])

    def test_modified_source_fails(self):
        (self.source / "lib.rs").write_text("pub fn different() {}\n")
        self.assertTrue(self.errors())

    def test_added_source_fails_even_if_not_tracked(self):
        (self.source / "new.rs").write_text("// new input\n")
        self.assertTrue(self.errors())

    def test_deleted_source_fails(self):
        (self.source / "lib.rs").unlink()
        self.assertTrue(self.errors())

    def test_missing_manifest_fails(self):
        self.manifest.unlink()
        self.assertTrue(self.errors())

    def test_symlink_fails_even_with_matching_content(self):
        original = self.source / "lib.rs"
        target = self.root / "external.rs"
        original.rename(target)
        original.symlink_to(target)
        self.assertTrue(self.errors())


if __name__ == "__main__":
    unittest.main()

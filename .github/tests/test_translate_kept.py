"""What main keeps for os.yml's job `translate`: the ONNX Runtime that job
would build, and no other."""
import importlib.util
import pathlib
import re
import sys
import unittest

GITHUB = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GITHUB))
spec = importlib.util.spec_from_file_location("translate_kept", GITHUB / "translate-kept.py")
translate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(translate)


class TranslateKept(unittest.TestCase):
    def test_the_key_says_what_it_holds(self):
        a, b = {"drv": "x.drv", "out": "/nix/store/a"}, {"drv": "x.drv", "out": "/nix/store/b"}
        self.assertRegex(translate.key(a), "^nix-translate-[0-9a-f]{32}$")
        self.assertNotEqual(translate.key(a), translate.key(b))

    def test_it_is_the_part_the_job_builds(self):
        check = translate.PART.split("#")[1].removesuffix(".onnxruntime")
        self.assertIn(f".#{check}\n", (GITHUB / "workflows/os.yml").read_text())

    def test_the_job_reads_the_folder_main_saves(self):
        saves = (GITHUB / "workflows/kept.yml").read_text()
        self.assertEqual(saves.count("path: ${{ runner.temp }}/translate\n"), 2)

    def test_what_changes_it_has_main_build_it(self):
        paths = re.search(r"\n    paths:\n((?:      - .*\n)+)", (GITHUB / "workflows/kept.yml").read_text())[1]
        for file in ("flake.lock", "app/android.nix", "core/translate/native/listen.nix", "core/translate/native/onnxruntime/**",
                     ".github/translate-kept.py", ".github/kept.py"):
            self.assertIn(f"- {file}\n", paths)


if __name__ == "__main__":
    unittest.main()

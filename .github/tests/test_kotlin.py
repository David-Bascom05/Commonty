"""The phone's Kotlin: two branches that each add a function of the same name
merge without a conflict, and only the build of the APK itself refuses the
pair. No lint of the Rust for Android reads these files."""

import re
import unittest
from collections import Counter
from pathlib import Path

JAVA = Path(__file__).resolve().parents[2] / "app/android/app/src/main/java"


def twice(text):
    """What Rust calls by its name (@JvmStatic), said more than once."""
    names = re.findall(r"@JvmStatic\s+(?:@\w+(?:\([^)]*\))?\s+)*(?:\w+\s+)*?fun\s+(\w+)", text)
    return sorted(n for n, times in Counter(names).items() if times > 1)


class Kotlin(unittest.TestCase):
    def test_no_function_is_there_twice(self):
        files = sorted(JAVA.rglob("*.kt"))
        self.assertTrue(files)
        self.assertIn("@JvmStatic", "".join(f.read_text() for f in files))
        self.assertEqual({f.name: t for f in files if (t := twice(f.read_text()))}, {})

    def test_a_pair_is_seen(self):
        one = "    @JvmStatic\n    fun metered(context: Context): String = a\n"
        self.assertEqual(twice(one), [])
        self.assertEqual(twice(one + one), ["metered"])


if __name__ == "__main__":
    unittest.main()

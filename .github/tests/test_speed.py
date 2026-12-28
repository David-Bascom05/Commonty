import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "storage"))
import speed


class Speed(unittest.TestCase):
    def test_reads_what_the_test_prints(self):
        self.assertEqual(speed.rate("6.5 years in 2 s on 4 cores: 3.5 years/s, 76778 operations/s, 84239 storage calls/s"), 76778)
        with self.assertRaises(SystemExit):
            speed.rate("test result: ok")

    def test_a_slow_machine_is_slow_for_both(self):
        self.assertTrue(speed.verdict([100, 700], [90, 690])[0])
        self.assertTrue(speed.verdict([1, 2], [1, 2])[0])

    def test_one_disturbed_run_counts_for_nothing(self):
        self.assertTrue(speed.verdict([1000, 990], [300, 980])[0])

    def test_a_slower_tree_fails(self):
        self.assertFalse(speed.verdict([1000, 990], [700, 740])[0])


if __name__ == "__main__":
    unittest.main()

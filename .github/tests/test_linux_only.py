#!/usr/bin/env python3
# .github/linux_only.py: a change touching only code compiled for Linux alone.
# Run: python3 -B .github/tests/test_linux_only.py
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import linux_only as lo  # noqa: E402


class Predicates(unittest.TestCase):
    def test_linux_only_forms(self):
        for p in ['target_os = "linux"',
                  'all(target_os = "linux", feature = "walk")',
                  'any(target_os = "linux", target_os = "android")',
                  'all(unix, not(target_os = "macos"))',
                  'all(unix, not(any(target_os = "macos", target_os = "ios")))',
                  'not(any(windows, target_vendor = "apple"))',
                  'all(not(windows), not(target_os = "macos"), test)',
                  'all(any(target_os = "linux", all(target_os = "android", feature = "x")), debug_assertions)']:
            self.assertTrue(lo.linux_only(p), p)

    def test_what_also_builds_on_windows_or_the_mac(self):
        for p in ['unix', 'not(windows)', 'not(target_os = "linux")', 'any(target_os = "linux", windows)',
                  'any(target_os = "linux", feature = "mac")', 'test', 'feature = "walk"',
                  'not(all(target_os = "linux", test))', 'any(unix, windows)', 'target_os = "macos"',
                  'all(unix, not(target_os = "android"))']:
            self.assertFalse(lo.linux_only(p), p)

    def test_unreadable_predicates_are_unclear(self):
        for p in ['', 'all(', 'target_os = linux', 'foo(bar)', 'not(a, b)', 'all(a b)', 'any(a,,b)']:
            with self.assertRaises(lo.Unclear, msg=p):
                lo.linux_only(p)


TEXT = '''use std::fs;

#[cfg(target_os = "linux")]
mod linux {
    // a comment with a } brace
    pub fn a() -> &'static str {
        let s = "} not the end {";
        let c = '}';
        s
    }

    #[cfg(test)]
    fn inner() {}
}

#[cfg(not(windows))]
fn unixish() {
    let r = r#"raw } "#;
}

#[cfg(all(unix, not(target_os = "macos")))]
const X: u8 = 1;

fn everywhere() {}
'''


class Changes(unittest.TestCase):
    def lines(self, needle):
        return [i + 1 for i, l in enumerate(TEXT.splitlines()) if needle in l]

    def test_inside_a_linux_only_item_nested_or_not(self):
        for needle in ("pub fn a", "let s = ", "let c = ", "fn inner", "const X", "mod linux"):
            n = self.lines(needle)
            self.assertTrue(lo.change_is_linux_only(TEXT, TEXT, n, n), needle)

    def test_outside_or_in_code_other_systems_build(self):
        for needle in ("use std::fs", "fn unixish", "let r = r#", "fn everywhere"):
            n = self.lines(needle)
            self.assertFalse(lo.change_is_linux_only(TEXT, TEXT, n, []), needle)
        # a blank line between items is outside them
        self.assertFalse(lo.change_is_linux_only(TEXT, TEXT, [2], []))

    def test_both_sides_must_be_inside(self):
        inside, outside = self.lines("let s = "), self.lines("fn everywhere")
        self.assertFalse(lo.change_is_linux_only(TEXT, TEXT, inside, outside))
        self.assertFalse(lo.change_is_linux_only(TEXT, None, inside, inside))
        self.assertFalse(lo.change_is_linux_only(TEXT, TEXT, [], []))

    def test_a_linux_only_file(self):
        text = '#![cfg(target_os = "linux")]\nfn a() {}\nfn b() {}\n'
        self.assertTrue(lo.change_is_linux_only(text, text, [2, 3], [3]))
        text = '#![cfg(unix)]\nfn a() {}\n'
        self.assertFalse(lo.change_is_linux_only(text, text, [2], []))

    def test_anything_unclear_asks_for_every_system(self):
        for text in ['#[cfg(target_os = "linux")]\nfn a() { let s = "unclosed; }\n',
                     '#[cfg(target_os = "linux")]\nfn a() { /* unclosed }\n',
                     '#[cfg(target_os = "linux")]\nfn a() {\n',
                     '#[cfg(target_os = linux)]\nfn a() {}\n']:
            self.assertFalse(lo.change_is_linux_only(text, text, [2], [2]), text)


if __name__ == "__main__":
    unittest.main()

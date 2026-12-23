#!/usr/bin/env python3
# The rules of .github/api.py: what is a crate's public API and what is not.
# Run: python3 -B .github/tests/test_api.py
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import api  # noqa: E402


def of(src, extra=None):
    with tempfile.TemporaryDirectory() as d:
        os.makedirs(os.path.join(d, "src"))
        with open(os.path.join(d, "Cargo.toml"), "w") as f:
            f.write('[package]\nname = "x"\n')
        with open(os.path.join(d, "src", "lib.rs"), "w") as f:
            f.write(src)
        for name, text in (extra or {}).items():
            os.makedirs(os.path.dirname(os.path.join(d, "src", name)), exist_ok=True)
            with open(os.path.join(d, "src", name), "w") as f:
                f.write(text)
        old = api.ROOT
        api.ROOT = d
        try:
            return api.api(".").splitlines()[1:]
        finally:
            api.ROOT = old


class Api(unittest.TestCase):
    def test_a_body_change_is_not_an_api_change(self):
        a = of("pub fn f(x: u32) -> u32 { x + 1 }\nfn g() {}\n")
        b = of("pub fn f(x: u32) -> u32 {\n    // other\n    let y = \"}\";\n    x * 2 + y.len() as u32\n}\nfn h() {}\n")
        self.assertEqual(a, b)
        self.assertEqual(a, ["crate: pub fn f(x: u32) -> u32"])

    def test_a_signature_change_is(self):
        self.assertNotEqual(of("pub fn f(x: u32) {}"), of("pub fn f(x: u64) {}"))

    def test_private_and_crate_items_are_not(self):
        self.assertEqual(of("pub(crate) fn f() {}\nfn g() {}\nstruct S;\nconst C: u8 = 1;\n"), [])

    def test_pub_fields_and_variants_are(self):
        lines = of("#[derive(Debug)]\npub struct S {\n    pub a: u8,\n    b: Vec<(u8, u8)>,\n}\npub enum E { A, B { x: u8 } }\n")
        self.assertIn("crate: #[derive(Debug)] pub struct S :: pub a: u8", lines)
        self.assertFalse(any("b: Vec" in x for x in lines))
        self.assertIn("crate: pub enum E :: B { x: u8 }", lines)

    def test_inherent_pub_methods_and_trait_impls_are(self):
        lines = of("pub struct S;\nimpl S {\n    pub fn a(&self) {}\n    fn b(&self) {}\n}\nimpl Clone for S { fn clone(&self) -> S { S } }\n")
        self.assertIn("crate: impl S :: pub fn a(&self)", lines)
        self.assertFalse(any("fn b" in x for x in lines))
        self.assertIn("crate: impl Clone for S", lines)

    def test_trait_items_are(self):
        lines = of("pub trait T {\n    fn a(&self) -> u8;\n    fn b(&self) {}\n}\n")
        self.assertIn("crate: pub trait T :: fn a(&self) -> u8", lines)
        self.assertIn("crate: pub trait T :: fn b(&self)", lines)

    def test_constants_by_type_not_value(self):
        self.assertEqual(of("pub const N: usize = 3;"), of("pub const N: usize = 4;"))

    def test_modules_are_followed_and_tests_left_out(self):
        lines = of("pub mod a;\nmod b;\n#[cfg(test)]\nmod tests { pub fn t() {} }\n",
                   {"a.rs": "pub fn in_a() {}\n", "b.rs": "pub fn in_b() {}\n"})
        self.assertIn("crate::a: pub fn in_a()", lines)
        self.assertIn("crate::b: pub fn in_b()", lines)
        self.assertFalse(any("fn t()" in x for x in lines))

    def test_a_module_named_by_path_is_followed(self):
        # as rustc finds them: a #[path] beside its file, or in the inline
        # module's folder; a file so named keeps its own modules beside it
        lines = of("mod c;\n", {
            "c.rs": '#[path = "up.rs"]\nmod upload;\nmod n { #[path = "deep.rs"] mod d; }\n',
            "up.rs": "pub fn take_upload() {}\nmod part;\n",
            "part.rs": "pub fn in_part() {}\n",
            "c/n/deep.rs": "pub fn deep() {}\n",
        })
        self.assertEqual(lines, ["crate::c::n::d: pub fn deep()", "crate::c::upload: pub fn take_upload()",
                                 "crate::c::upload::part: pub fn in_part()"])

    def test_a_module_without_its_file_fails_by_name(self):
        for src, where in (("mod gone;", "src/gone/mod.rs"), ('#[path = "x.rs"] mod gone;', "src/x.rs")):
            with self.assertRaises(SystemExit) as e:
                of(src)
            self.assertIn("crate::gone", str(e.exception))
            self.assertIn(where, str(e.exception))

    def test_cfg_is_kept(self):
        self.assertEqual(of("#[cfg(desktop)]\npub fn f() {}"), ["crate: #[cfg(desktop)] pub fn f()"])

    def test_comments_and_strings_never_confuse_it(self):
        lines = of('/* pub fn no() {} */\npub const S: &str = "pub fn no() { }";\n// pub fn no2() {}\npub fn yes() {}\n')
        self.assertEqual(sorted(lines), ["crate: pub const S: &str", "crate: pub fn yes()"])

    def test_every_crate_has_its_api_written(self):
        stale = [d for d in api.members() if not os.path.isfile(os.path.join(api.ROOT, d, api.NAME))
                 or open(os.path.join(api.ROOT, d, api.NAME)).read() != api.api(d)]
        self.assertEqual(stale, [], "run python3 .github/api.py")


if __name__ == "__main__":
    unittest.main()

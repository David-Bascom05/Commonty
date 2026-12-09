#!/usr/bin/env python3
# No Commonty service sets a cookie for the whole domain (docs/design/compute.md,
# Addresses and domains): members' sites live under commonty.org, and a
# cookie with Domain=commonty.org would reach every one of them, or one of
# theirs would reach ours. A cookie Commonty sets is host-only: named
# __Host- (browsers then refuse any Domain attribute) and never given one.
#   python3 tests/cookies.py <tree>        exits 1 and says where, if not
import os
import re
import sys

ROOTS = ["app", "core", "workers", "os", "fleet", "tests", "nix"]
SKIP_DIRS = {"node_modules", "target", ".git", "android/app/build"}
SKIP_FILES = {"tests/cookies.py", "core/accounts/client/src/leaked.txt"}
EXT = {".rs", ".js", ".mjs", ".ts", ".html", ".nix", ".sh", ".py", ".kt", ".conf", ".toml", ".json", ".yml", ".yaml", ".go"}

# a cookie attribute naming a domain, in any language or config
DOMAIN_ATTR = re.compile(r"""(?ix)
    ;\s*domain\s*=                       # "...; Domain=commonty.org"
  | cookie[_-]?domain\b                # cookie_domain, cookieDomain, proxy_cookie_domain
  | \.domain\s*\(\s*["']                 # cookie::Cookie::build(..).domain("...")
  | \bdomain\s*:\s*["'][^"']*commonty    # { domain: ".commonty.org" }
""")
# anything that sets a cookie
SETS = re.compile(r"""(?ix)
    set-cookie | set_cookie | setcookie | document\.cookie\s*= | cookies\s*\.\s*set\s*\( | cookie::cookie | \bcookiejar\b
""")
HOST_PREFIX = re.compile(r"__Host-")


def files(tree):
    for root in ROOTS:
        base = os.path.join(tree, root)
        for d, dirs, names in os.walk(base):
            rel_d = os.path.relpath(d, tree)
            dirs[:] = [x for x in dirs if x not in SKIP_DIRS and os.path.join(rel_d, x) not in SKIP_DIRS]
            for n in names:
                rel = os.path.normpath(os.path.join(rel_d, n))
                if rel in SKIP_FILES or os.path.splitext(n)[1] not in EXT:
                    continue
                yield rel, os.path.join(d, n)


def problems(tree):
    out = []
    for rel, path in files(tree):
        try:
            text = open(path, encoding="utf-8").read()
        except (UnicodeDecodeError, OSError):
            continue
        for i, line in enumerate(text.splitlines(), 1):
            if DOMAIN_ATTR.search(line) and re.search(r"(?i)cookie|;\s*domain", line):
                out.append(f"{rel}:{i}: a cookie given a Domain: cookies here are host-only")
            elif SETS.search(line) and not HOST_PREFIX.search(line) and not line.lstrip().startswith(("//", "#", "--", "*")):
                out.append(f"{rel}:{i}: a cookie not named __Host-: browsers then accept a Domain for it")
    return out


def selftest():
    bad = [
        'headers.set("set-cookie", "s=1; Domain=commonty.org; Secure")',
        'res.headers.append("Set-Cookie", `__Host-s=${v}; Domain=.commonty.org`)',
        "proxy_cookie_domain ~ .commonty.org;",
        'Cookie::build(("s", v)).domain("commonty.org")',
        'document.cookie = "a=b"',
        'cookies.set("sid", v, { domain: ".commonty.org" })',
    ]
    good = [
        'headers.append("set-cookie", "__Host-s=1; Path=/; Secure; HttpOnly; SameSite=Lax")',
        "// no cookies are ever set or read",
        "let domain = url.host();",
    ]
    import tempfile

    for line, want in [(b, True) for b in bad] + [(g, False) for g in good]:
        with tempfile.TemporaryDirectory() as t:
            os.makedirs(os.path.join(t, "workers"))
            open(os.path.join(t, "workers", "x.js"), "w").write(line + "\n")
            got = bool(problems(t))
            assert got == want, f"{'missed' if want else 'wrongly flagged'}: {line}"


if __name__ == "__main__":
    selftest()
    found = problems(sys.argv[1])
    for p in found:
        print(p)
    if found:
        sys.exit(1)
    print("no cookie for the whole domain, and every cookie host-only")

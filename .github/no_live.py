#!/usr/bin/env python3
"""No test reaches a live service: every host of ours that fleet/fleet.json
pins leads nowhere on this runner. The step after the checkout in every test
job (tests/test_no_live.py); a deploy (release.yml) does not take it.

python3 .github/no_live.py
"""
import json
import pathlib
import re
import socket
import subprocess
import sys

FLEET = pathlib.Path(__file__).resolve().parent.parent / "fleet" / "fleet.json"
NOWHERE = {"0.0.0.0", "::"}


def hosts(fleet):
    """The pinned hosts under our own domain, and the domain itself."""
    domain = json.loads(fleet)["sshDomain"]
    own = re.findall(rf"https?://((?:[a-z0-9-]+\.)*{re.escape(domain)})(?=[:/\"])", fleet)
    return sorted({domain, *own})


def lines(names):
    # both families: with one alone the other is still asked of DNS
    return "".join(f"{ip} {h}\n" for h in names for ip in ("0.0.0.0", "::"))


def block(text):
    if sys.platform == "win32":
        with open(r"C:\Windows\System32\drivers\etc\hosts", "a", encoding="ascii") as f:
            f.write("\n" + text)
        subprocess.run(["ipconfig", "/flushdns"], check=True, stdout=subprocess.DEVNULL)
        return
    subprocess.run(["sudo", "tee", "-a", "/etc/hosts"], input="\n" + text, text=True, check=True, stdout=subprocess.DEVNULL)
    if sys.platform == "darwin":
        subprocess.run(["sudo", "dscacheutil", "-flushcache"], check=True)
        subprocess.run(["sudo", "killall", "-HUP", "mDNSResponder"], check=False)


def reached(names):
    """Those that still lead somewhere."""
    out = []
    for h in names:
        try:
            at = {a[4][0] for a in socket.getaddrinfo(h, 443)}
        except socket.gaierror:
            continue
        if at - NOWHERE:
            out.append(f"{h}: {', '.join(sorted(at))}")
    return out


if __name__ == "__main__":
    names = hosts(FLEET.read_text())
    block(lines(names))
    left = reached(names)
    if left:
        sys.exit("still reachable:\n" + "\n".join(left))
    print("lead nowhere on this runner: " + ", ".join(names))

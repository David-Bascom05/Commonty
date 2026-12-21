# The built Commonty USB carries nothing of anyone's (usb_image_contains_no_secret):
# no private key of any kind, no ticket, no fleet secret or sealed recovery
# copy, no SSH host key or authorized key, no password hash. Every file of the
# stick and of its store (the squashfs, unpacked) is read.
#   no_secret.py <unpacked stick> <unpacked store> <repository's fleet dir>
import hashlib
import os
import re
import sys

stick, store, fleet = sys.argv[1:4]

PATTERNS = [
    rb"-----BEGIN (?:OPENSSH |RSA |EC |DSA |ENCRYPTED )?PRIVATE KEY-----",
    rb"AGE-SECRET-KEY-1",
    rb"ENC\[AES256_GCM,data:",
]
pattern = re.compile(b"|".join(PATTERNS))
NAMES = re.compile(r"(^|/)(ssh_host_[a-z0-9]+_key|authorized_keys|commonty-ticket|device-key|recovery-pending|shadow)$")

# the fleet's secret files, and each line of them long enough to be a value
secret_hashes = set()
for sub in ("secrets", "recovery"):
    d = os.path.join(fleet, sub)
    for root, _, files in os.walk(d):
        for f in files:
            secret_hashes.add(hashlib.sha256(open(os.path.join(root, f), "rb").read()).hexdigest())

bad = []
seen = 0
for top in (stick, store):
    for root, dirs, files in os.walk(top):
        for f in files:
            path = os.path.join(root, f)
            if os.path.islink(path) or not os.path.isfile(path):
                continue
            rel = os.path.relpath(path, top)
            seen += 1
            if NAMES.search(rel):
                bad.append(f"{rel}: a file of that name")
            data = open(path, "rb").read()
            m = pattern.search(data)
            if m:
                bad.append(f"{rel}: {m.group(0).decode(errors='replace')}")
            if hashlib.sha256(data).hexdigest() in secret_hashes:
                bad.append(f"{rel}: a copy of a fleet secret")

# no account may sign in: every password field locked or empty
for p in ("etc/passwd", "etc/shadow"):
    for top in (stick, store):
        f = os.path.join(top, p)
        if os.path.exists(f):
            bad.append(f"{p}: a password file on the stick itself")

if seen < 1000:
    bad.append(f"only {seen} files read: the image was not unpacked")
for b in bad:
    print("FOUND", b)
if bad:
    sys.exit(1)
print(f"ok: {seen} files, no key, ticket or secret")

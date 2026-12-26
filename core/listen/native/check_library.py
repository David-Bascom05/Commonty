"""What libcommonty_listen must be on Windows and macOS (the same three things core/listen/native/offline.sh holds on Linux):
it gives our three functions and nothing else, needs only the system's own libraries, and reaches no network.

python3 check_library.py windows|macos LIBRARY
"""
import re
import subprocess
import sys

EXPORTS = {"commonty_listen_close", "commonty_listen_hear", "commonty_listen_open"}
# the system's own libraries the library may need
WINDOWS_NEEDS = {"kernel32.dll", "advapi32.dll", "shell32.dll", "user32.dll", "ole32.dll", "oleaut32.dll", "bcrypt.dll", "ntdll.dll", "dbghelp.dll", "version.dll", "psapi.dll", "setupapi.dll", "cfgmgr32.dll", "shlwapi.dll", "api-ms-win-core-path", "ucrtbase.dll", "vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "api-ms-win-crt"}
MACOS_NEEDS = {"/usr/lib/libSystem.B.dylib", "/usr/lib/libc++.1.dylib", "/usr/lib/libobjc.A.dylib",
               "/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation", "/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation"}
# what opens a connection, runs another program, or holds an address to report to
NETWORK = re.compile(r"(?i)^_?(socket|socketpair|connect|bind|listen|accept4?|send|sendto|sendmsg|recv|recvfrom|recvmsg|getaddrinfo|gethostby\w*|"
                     r"wsastartup|wsasocket\w*|ws2_32|winhttp\w*|wininet\w*|internet\w+|urlmon\w*|createprocess\w*|shellexecute\w*|winexec|"
                     r"execv\w*|execl\w*|posix_spawn\w*|system|popen|fork)$")
REPORTS = re.compile(rb"(?i)[a-z0-9]\.microsoft\.com|aria\.|1DS|HttpClient|ingestion|instrumentation *key")


def run(*cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


def windows(library):
    """Everything wrong with it, so that one run on that system says all"""
    exports = set(re.findall(r"^\s+\d+\s+[0-9A-F]+\s+[0-9A-F]+\s+(\S+)", run("dumpbin", "/exports", library), re.M))
    imports = run("dumpbin", "/imports", library)
    needs = sorted(set(re.findall(r"^\s+(\S+\.dll)\s*$", imports, re.M | re.I)))
    names = set(re.findall(r"^\s+[0-9A-F]+\s+(\S+)\s*$", imports, re.M))
    return faults(exports, needs, [d for d in needs if not any(d.lower().startswith(n) for n in WINDOWS_NEEDS)], names)


def macos(library):
    # a leading underscore is the system's own way of writing every C name
    defined = {l.split()[-1].removeprefix("_") for l in run("nm", "-gU", library).splitlines() if len(l.split()) == 3}
    # the first is the library's own name
    needs = re.findall(r"^\s+(\S+) \(", run("otool", "-L", library), re.M)[1:]
    names = {l.split()[-1] for l in run("nm", "-u", library).splitlines() if l.split()}
    return faults(defined, needs, [d for d in needs if d not in MACOS_NEEDS], names)


def faults(exports, needs, foreign, names):
    print("needs:", *needs)
    out = []
    if exports != EXPORTS:
        out.append(f"exports something else: {sorted(exports)}")
    if not needs or not names:
        out.append("what it needs could not be read")
    if foreign:
        out.append(f"needs {foreign}")
    network = sorted(n for n in names if NETWORK.match(n))
    if network:
        out.append(f"can reach further than its own process: {network}")
    return out


def main():
    system, library = sys.argv[1], sys.argv[2]
    found = {"windows": windows, "macos": macos}[system](library)
    if REPORTS.search(open(library, "rb").read()):
        found.append("holds an address or a sender of reports")
    if found:
        sys.exit("\n".join(f"{library}: {f}" for f in found))
    print("ok:", library)


if __name__ == "__main__":
    main()

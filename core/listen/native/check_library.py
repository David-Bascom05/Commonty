"""What libcommonty_listen must be on Windows and macOS (the same three things core/listen/native/offline.sh holds on Linux):
it gives our three functions and nothing else, needs only the system's own libraries, and reaches no network.

python3 check_library.py windows|macos LIBRARY
"""
import re
import subprocess
import sys

EXPORTS = {"commonty_listen_close", "commonty_listen_hear", "commonty_listen_open"}
# the system's own libraries the library may need
WINDOWS_NEEDS = {"kernel32.dll", "advapi32.dll", "shell32.dll", "user32.dll", "ole32.dll", "oleaut32.dll", "bcrypt.dll", "ntdll.dll", "dbghelp.dll", "version.dll", "psapi.dll", "setupapi.dll", "cfgmgr32.dll", "ucrtbase.dll", "vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "api-ms-win-crt"}
MACOS_NEEDS = {"/usr/lib/libSystem.B.dylib", "/usr/lib/libc++.1.dylib"}
# what opens a connection, runs another program, or holds an address to report to
NETWORK = re.compile(r"(?i)^_?(socket|socketpair|connect|bind|listen|accept4?|send|sendto|sendmsg|recv|recvfrom|recvmsg|getaddrinfo|gethostby\w*|"
                     r"wsastartup|wsasocket\w*|ws2_32|winhttp\w*|wininet\w*|internet\w+|urlmon\w*|createprocess\w*|shellexecute\w*|winexec|"
                     r"execv\w*|execl\w*|posix_spawn\w*|system|popen|fork)$")
REPORTS = re.compile(rb"(?i)[a-z0-9]\.microsoft\.com|aria\.|1DS|HttpClient|ingestion|instrumentation *key")


def run(*cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


def bad(library, why):
    sys.exit(f"{library}: {why}")


def windows(library):
    exports = set(re.findall(r"^\s+\d+\s+[0-9A-F]+\s+[0-9A-F]+\s+(\S+)", run("dumpbin", "/exports", library), re.M))
    if exports != EXPORTS:
        bad(library, f"exports something else: {sorted(exports)}")
    imports = run("dumpbin", "/imports", library)
    for dll in re.findall(r"^\s+(\S+\.dll)\s*$", imports, re.M):
        if not any(dll.lower().startswith(n) for n in WINDOWS_NEEDS):
            bad(library, f"needs {dll}")
    names = set(re.findall(r"^\s+[0-9A-F]+\s+(\S+)\s*$", imports, re.M))
    found = sorted(n for n in names if NETWORK.match(n))
    if found:
        bad(library, f"can reach further than its own process: {found}")


def macos(library):
    defined = {l.split()[-1].lstrip("_") for l in run("nm", "-gU", library).splitlines() if l.split()}
    if {n for n in defined if n.startswith("commonty")} != EXPORTS or len(defined) != len(EXPORTS):
        bad(library, f"exports something else: {sorted(defined)}")
    for dylib in re.findall(r"^\s+(\S+) \(", run("otool", "-L", library), re.M)[1:]:
        if dylib not in MACOS_NEEDS:
            bad(library, f"needs {dylib}")
    found = sorted(n for n in (l.split()[-1] for l in run("nm", "-u", library).splitlines() if l.split()) if NETWORK.match(n))
    if found:
        bad(library, f"can reach further than its own process: {found}")


def main():
    system, library = sys.argv[1], sys.argv[2]
    {"windows": windows, "macos": macos}[system](library)
    if REPORTS.search(open(library, "rb").read()):
        bad(library, "holds an address or a sender of reports")
    print("ok:", library)


if __name__ == "__main__":
    main()

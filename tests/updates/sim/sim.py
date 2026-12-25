#!/usr/bin/env python3
"""A crash at every step of a box's update (docs/design/testing/updates-os.md).

The real `commonty-agent`, unchanged, in a mount namespace of its own: /run
and the system profile are a scratch tmpfs, and every program it runs
(systemctl, switch-to-configuration, nix-store, curl, ...) is a stand-in from
fake.sh that keeps the box's state in files. The stand-ins count their calls;
at call K the harness's fault happens:

  fail   the call fails and does nothing (a full boot partition, a bad disk)
  kill   the agent dies before it (out of memory); the box stays up, and the
         revert timer may fire before the next update or after it
  power  the box loses power before it, and boots again

Then the box is left to run its boot check and update timer until nothing
moves, and these must hold:

  keeps-what-it-runs  the release it says it keeps is the one it runs, and is
                      the one its next boot gives
  healthy             it ends on a system that passes its checks
  not-again           a release it marked failed is not running
  proved              a release it counts as booted passed its boot check
  moves-on            a good release published afterwards is taken

  sudo python3 tests/updates/sim/sim.py --agent target/debug/commonty-agent

With --from <agent>, releases side by side: the box is installed with that
older agent, which takes release 2; release 2 and those after carry --agent,
which reads what the old one left. Only power cuts then: a fault elsewhere is
the old agent's own.

  git worktree add /tmp/old v0.46 && cargo build -p commonty --bin commonty-agent \\
    --manifest-path /tmp/old/Cargo.toml   # then --from /tmp/old/target/debug/...

One fault is repeatable from its line: --only <release kind> --fault <mode>:<K>.
"""
import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
WORLD = "/run/sim"
PROFILE = "/nix/var/nix/profiles/system"
INSIDE = "COMMONTY_SIM_NAMESPACE"
# exit code: the box could not be set up, nothing was tried
NO_WORLD = 3
# the agent looks here for a battery: empty in the sim, whatever runs it has
POWER = "/sys/class/power_supply"
FAKES = ["systemctl", "zpool", "curl", "date", "df", "nix-store", "nix", "nix-env", "systemd-run"]

# what each release does on the box, and whether booting into it is needed
KINDS = {
    # healthy, switched to without a restart
    "good": dict(restart=False),
    # healthy, a new kernel command line: restarted into
    "good-kernel": dict(restart=True),
    # sshd does not run under it
    "no-ssh": dict(restart=False, unhealthy=True),
    "no-ssh-kernel": dict(restart=True, unhealthy=True),
    # its kernel never reaches a running system (firmware left out, a TPM
    # that will not unlock)
    "never-boots": dict(restart=True, never_boots=True),
    # it hangs as soon as it is switched to; the watchdog restarts the box
    "hangs": dict(restart=False, hangs=True),
}


def enter_namespace(argv):
    """this program again, with mounts of its own"""
    flags = ["-m"] if os.geteuid() == 0 else ["-r", "-m"]
    os.environ[INSIDE] = os.readlink("/proc/self/ns/mnt")
    os.execvp("unshare", ["unshare", *flags, sys.executable, "-I", os.path.abspath(__file__), *argv])


def mount(*args):
    done = subprocess.run(["mount", *args], capture_output=True, text=True)
    if done.returncode:
        raise OSError(" ".join(done.stderr.split()))


def folder(at):
    """The folder `at`, where the machine may have none (no Nix, no power
    supplies). Then a root of the namespace's own has it, and beside it
    everything the machine has: nothing is made on the machine itself"""
    if os.path.isdir(at):
        return
    root = tempfile.mkdtemp(prefix="sim-root-", dir="/run")
    os.chmod(root, 0o755)
    above = "/"
    for name in at.strip("/").split("/"):
        for other in os.listdir(above) if os.path.isdir(above) else []:
            real = os.path.join(above, other)
            if other == name:
                continue
            if os.path.islink(real):
                os.symlink(os.readlink(real), root + real)
                continue
            if os.path.isdir(real):
                os.mkdir(root + real)
            else:
                open(root + real, "w").close()
            mount("--rbind", real, root + real)
        above = os.path.join(above, name)
        os.mkdir(root + above)
    os.chroot(root)
    os.chdir("/")


def mount_world():
    # never outside the namespace: these hide the machine's own
    if os.environ.get(INSIDE) in (None, os.readlink("/proc/self/ns/mnt")):
        sys.exit("sim: not in a mount namespace of its own")
    mount("-t", "tmpfs", "tmpfs", "/run")
    for at in [os.path.dirname(PROFILE), POWER]:
        folder(at)
        mount("-t", "tmpfs", "tmpfs", at)


def write(path, text, mode=None):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    if mode:
        os.chmod(path, mode)


def read(path, default=""):
    try:
        with open(path) as f:
            return f.read()
    except FileNotFoundError:
        return default


def link(target, at):
    new = at + ".new"
    if os.path.lexists(new):
        os.remove(new)
    os.symlink(target, new)
    os.replace(new, at)


class Keys:
    """one release key, and each release signed once for the whole run"""

    def __init__(self, at):
        os.makedirs(at)
        self.at = at
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", f"{at}/key"], check=True)
        public = read(f"{at}/key.pub").strip()
        namespaces = "commonty-release,commonty-release-index,commonty-release-log"
        self.signers = f'admin namespaces="{namespaces}" {public}\n'
        self.signed = {}

    def release(self, counter, kind):
        if (counter, kind) not in self.signed:
            words = json.dumps({
                "counter": counter, "rev": "r", "created": 1,
                "boxes": {"box": {"system": system(counter, kind), "closure": closure(system(counter, kind)), "bytes": 1}},
            })
            file = f"{self.at}/{counter}-{kind}.json"
            write(file, words)
            subprocess.run(["ssh-keygen", "-q", "-Y", "sign", "-n", "commonty-release", "-f", f"{self.at}/key", file],
                           check=True)
            self.signed[counter, kind] = (words, read(file + ".sig"))
        return self.signed[counter, kind]


def system(counter, kind):
    return f"{WORLD}/store/{counter}-{kind}"


def closure(path):
    """what release::closure makes of the stand-in `nix path-info`"""
    import hashlib

    return hashlib.sha256(f"{path} sha256:x\n".encode()).hexdigest()


class Box:
    """The machine: its boot loader, what runs, and the agent's state"""

    def __init__(self, agent, keys, old=None):
        self.agent, self.keys, self.old = agent, keys, old or agent
        shutil.rmtree(WORLD, ignore_errors=True)
        for at in [PROFILE, *(f"{os.path.dirname(PROFILE)}/{n}" for n in os.listdir(os.path.dirname(PROFILE)))]:
            if os.path.lexists(at):
                os.remove(at)
        for name in FAKES:
            write(f"{WORLD}/bin/{name}", f'#!/bin/sh\nexec sh "{HERE}/fake.sh" {name} "$@"\n', 0o755)
        write(f"{WORLD}/signers", keys.signers)
        for d in ["state", "source", "source-trials"]:
            os.makedirs(f"{WORLD}/{d}")
        self.log = []
        # systems whose boot check has passed
        self.proved = {system(1, "good")}
        # installed, on release 1, kept and booted
        self.make_system(1, "good")
        link(system(1, "good"), PROFILE)
        write(f"{WORLD}/loader", f"{system(1, 'good')} good\n")
        write(f"{WORLD}/state/state.json", json.dumps({"counter": 1, "authorized": 1}))
        self.publish(1, "good")
        link(system(1, "good"), "/run/current-system")
        link(system(1, "good"), "/run/booted-system")

    def make_system(self, counter, kind):
        at, how = system(counter, kind), KINDS[kind]
        if os.path.exists(at):
            return
        for part in ["kernel", "initrd", "kernel-modules"]:
            write(f"{at}/{part}", part)
            # every system has the same kernel: the command line alone says
            os.remove(f"{at}/{part}")
            write(f"{WORLD}/store/{part}", part)
            os.symlink(f"{WORLD}/store/{part}", f"{at}/{part}")
        write(f"{at}/kernel-params", f"test={counter}" if how["restart"] else "test=0")
        for flag in ["unhealthy", "never_boots", "hangs"]:
            if how.get(flag):
                write(f"{at}/{flag}", "")
        write(f"{at}/bin/switch-to-configuration",
              f'#!/bin/sh\nexec sh "{HERE}/fake.sh" switch "{at}" "$@"\n', 0o755)

    def publish(self, counter, kind):
        self.make_system(counter, kind)
        words, sig = self.keys.release(counter, kind)
        write(f"{WORLD}/source/release.json", words)
        write(f"{WORLD}/source/release.json.sig", sig)

    def fault(self, mode, at):
        write(f"{WORLD}/fault", f"{mode} {at}\n")

    def calls(self):
        return int(read(f"{WORLD}/calls", "0") or 0)

    def state(self):
        return json.loads(read(f"{WORLD}/state/state.json", "{}"))

    def run_agent(self, step):
        """One run of the agent's unit: its exit, and whether the box must boot"""
        env = {"PATH": f"{WORLD}/bin:/usr/bin:/bin", "SIM": WORLD, "PROFILE": PROFILE, "HOME": WORLD}
        # each release runs its own agent: the installed one is release 1's
        installed = os.path.realpath("/run/current-system") == system(1, "good")
        done = subprocess.run(
            [self.old if installed else self.agent, "--name=box", "--source=http://source", "--cache=http://source",
             f"--signers={WORLD}/signers", f"--state={WORLD}/state", "--deadline=0",
             "--signature-retry=0", "--before-restart=true", step],
            env=env, capture_output=True, text=True, start_new_session=True, timeout=60)
        self.log.append(f"$ {step} -> {done.returncode}\n{done.stdout}{done.stderr}")
        power = os.path.exists(f"{WORLD}/power-cut")
        reboot = os.path.exists(f"{WORLD}/reboot")
        for f in ["power-cut", "reboot"]:
            if os.path.exists(f"{WORLD}/{f}"):
                os.remove(f"{WORLD}/{f}")
        return done.returncode, power or reboot

    def boot(self):
        """The boot loader and what follows it, until a system stays up"""
        for _ in range(12):
            for transient in ["revert", "boot-check-failed"]:
                if os.path.exists(f"{WORLD}/{transient}"):
                    os.remove(f"{WORLD}/{transient}")
            entries = [line.split() for line in read(f"{WORLD}/loader").splitlines()]
            # newest first; one with no tries left goes last
            usable = [e for e in entries if e[1] != "0"]
            entry = usable[-1] if usable else entries[-1]
            if entry[1].isdigit() and entry[1] != "0":
                entry[1] = str(int(entry[1]) - 1)
            write(f"{WORLD}/loader", "".join(f"{s} {t}\n" for s, t in entries))
            up = entry[0]
            if os.path.exists(f"{up}/never_boots"):
                self.log.append(f"# {os.path.basename(up)} does not boot")
                continue
            link(up, "/run/current-system")
            link(up, "/run/booted-system")
            self.log.append(f"# booted {os.path.basename(up)}")
            code, again = self.run_agent("boot-check")
            if again:
                continue
            if code != 0:
                write(f"{WORLD}/boot-check-failed", "")
            else:
                self.proved.add(up)
                # boot-complete.target: systemd-bless-boot keeps the entry
                entries = [line.split() for line in read(f"{WORLD}/loader").splitlines()]
                write(f"{WORLD}/loader", "".join(f"{s} {'good' if s == up else t}\n" for s, t in entries))
            return
        raise Broken("boots", "the box restarts for ever")

    def timer(self):
        """commonty-revert fires, if armed"""
        target = read(f"{WORLD}/revert").strip()
        if target:
            os.remove(f"{WORLD}/revert")
            link(target, "/run/current-system")
            self.log.append(f"# the revert timer: back to {os.path.basename(target)}")

    def settle(self, timer_first):
        """timer runs of the update until a whole one changes nothing. An armed
        revert timer fires before the first of them or after it"""
        if timer_first:
            self.timer()
        before = None
        for _ in range(10):
            if os.path.exists(f"{WORLD}/power-cut") or os.path.exists(f"{WORLD}/reboot"):
                raise AssertionError("a reboot left unserved")
            _, again = self.run_agent("update")
            self.timer()
            if again:
                self.boot()
                continue
            now = (self.state(), os.readlink("/run/current-system"), os.readlink("/run/booted-system"),
                   read(f"{WORLD}/loader"))
            if now == before:
                return
            before = now
        raise Broken("settles", "ten updates and it still moves")

    def next_boot_gives(self):
        entries = [line.split() for line in read(f"{WORLD}/loader").splitlines()]
        usable = [e for e in entries if e[1] != "0"]
        return (usable[-1] if usable else entries[-1])[0]


class Broken(Exception):
    def __init__(self, promise, why):
        super().__init__(f"{promise}: {why}")
        self.promise = promise


def holds(box):
    state, running = box.state(), os.path.realpath("/run/current-system")
    name = os.path.basename
    counter, after = state.get("counter"), box.next_boot_gives()
    kept = int(name(running).split("-")[0])
    if counter != kept:
        raise Broken("keeps-what-it-runs", f"it says it keeps release {counter} and runs {name(running)}")
    if after != running:
        raise Broken("keeps-what-it-runs", f"it runs {name(running)} and its next boot gives {name(after)}")
    if os.path.exists(f"{running}/unhealthy"):
        raise Broken("healthy", f"it ends on {name(running)}")
    if kept in state.get("failed", []):
        raise Broken("not-again", f"it runs {name(running)}, which it marked failed")
    booted = os.path.realpath("/run/booted-system")
    if not state.get("unbooted") and not state.get("trial") and booted == running and booted not in box.proved:
        raise Broken("proved", f"it counts {name(booted)} as booted, whose boot check never passed")


def scenario(box, kind, mode, at, timer_first):
    box.publish(2, kind)
    if at:
        box.fault(mode, at)
    # the first update, by the timer
    _, again = box.run_agent("update")
    if again or os.path.exists(f"{WORLD}/hung"):
        if os.path.exists(f"{WORLD}/hung"):
            os.remove(f"{WORLD}/hung")
        box.boot()
    box.settle(timer_first)
    holds(box)
    box.boot()
    box.settle(timer_first)
    holds(box)
    # whatever happened, the box is not stuck: the next good release arrives
    box.publish(3, "good-kernel")
    box.settle(timer_first)
    holds(box)
    if box.state()["counter"] != 3:
        raise Broken("moves-on", f"release 3 is out and it keeps {box.state()['counter']}")


def waits_on_battery(box):
    """nothing is installed while the box runs on its battery, and it is once
    the mains is back; a release that fails its health check is still taken
    back off, on battery or not"""
    for name, files in [("AC", {"type": "Mains", "online": "0"}), ("BAT0", {"type": "Battery"})]:
        for file, value in files.items():
            write(f"{POWER}/{name}/{file}", value + "\n")
    box.publish(2, "good")
    box.run_agent("update")
    if os.path.realpath("/run/current-system") != system(1, "good") or box.state().get("trial"):
        raise Broken("on-battery", "it installed a release on its battery")
    write(f"{POWER}/AC/online", "1\n")
    box.settle(False)
    if box.state()["counter"] != 2:
        raise Broken("on-battery", "the mains is back and it took nothing")
    # an unhealthy release, the cord pulled as it is switched to
    box.make_system(3, "no-ssh")
    write(f"{system(3, 'no-ssh')}/unplugs", "")
    box.publish(3, "no-ssh")
    box.run_agent("update")
    if read(f"{POWER}/AC/online").strip() != "0":
        raise Broken("on-battery", "the cord was not pulled")
    if os.path.realpath("/run/current-system") != system(2, "good") or 3 not in box.state().get("failed", []):
        raise Broken("on-battery", "on battery it did not go back from a release that failed")
    shutil.rmtree(f"{POWER}/AC")
    shutil.rmtree(f"{POWER}/BAT0")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--agent", required=True, help="the commonty-agent to run")
    p.add_argument("--from", dest="old", help="the older release's commonty-agent")
    p.add_argument("--only", choices=KINDS, help="one release kind")
    p.add_argument("--fault", help="one fault, as power:4; with --log, its whole story")
    p.add_argument("--log", action="store_true")
    args = p.parse_args()
    agent = os.path.abspath(args.agent)
    old = args.old and os.path.abspath(args.old)
    # under /run, which the namespace hides: a copy the box can reach
    if agent.startswith("/run/") or (old or "").startswith("/run/"):
        sys.exit("sim: the agent may not be under /run")
    if args.only:
        if INSIDE not in os.environ:
            enter_namespace(sys.argv[1:])
        try:
            mount_world()
            keys = Keys("/run/sim-keys")
        except (OSError, subprocess.CalledProcessError) as why:
            print(f"sim: the box cannot be set up here: {why}")
            sys.exit(NO_WORLD)
    elif args.fault:
        sys.exit("sim: --fault needs --only")
    else:
        sys.exit(every_kind(agent, old))
    found = {}
    runs = 0
    for kind in [args.only]:
        # the installed agent alone decides this one
        if kind == "good" and not old:
            box = Box(agent, keys)
            try:
                waits_on_battery(box)
            except Broken as why:
                sys.exit(f"sim: {why}\n" + "\n".join(box.log))
        # how many calls the undisturbed update makes
        box = Box(agent, keys, old)
        try:
            scenario(box, kind, None, 0, False)
        except Broken as why:
            sys.exit(f"sim: {kind} with no fault at all: {why}\n" + "\n".join(box.log))
        told = "\n".join(box.log)
        if kind == "never-boots" and (told.count("release 2 did not stay") != 2 or "release 2 failed here before" not in told):
            sys.exit(f"sim: {kind}: not two chances and then never again\n{told}")
        box = Box(agent, keys, old)
        box.publish(2, kind)
        _, again = box.run_agent("update")
        if again or os.path.exists(f"{WORLD}/hung"):
            box.boot()
        box.settle(False)
        calls = box.calls()

        if args.fault:
            mode, at = args.fault.split(":")
            faults = [(mode, int(at))]
        else:
            modes = ["power"] if old else ["fail", "kill", "power"]
            faults = [(m, k) for m in modes for k in range(1, calls + 1)]
        for mode, at in faults:
            for timer_first in [True, False] if mode != "power" else [False]:
                box = Box(agent, keys, old)
                runs += 1
                try:
                    scenario(box, kind, mode, at, timer_first)
                except Broken as why:
                    hit = read(f"{WORLD}/hit").strip()
                    line = f"--only {kind} --fault {mode}:{at}"
                    found.setdefault((why.promise, mode, hit), (str(why), line, box.log))
                if args.log and args.fault:
                    print("\n".join(box.log))
    for (promise, mode, hit), (why, line, log) in sorted(found.items()):
        print(f"BROKEN {why}\n  {mode} at `{hit}`; again with: {line}")
    print(f"{kind}: {runs} faults tried, {len(found)} broke a promise")
    sys.exit(1 if found else 0)


def every_kind(agent, old):
    """one box for each kind of release, side by side, each in its own mounts"""
    boxes = [
        subprocess.Popen([sys.executable, "-I", os.path.abspath(__file__), "--agent", agent, "--only", kind,
                          *(["--from", old] if old else [])],
                         env={k: v for k, v in os.environ.items() if k != INSIDE},
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        for kind in KINDS
    ]
    worst = 0
    for box in boxes:
        print(box.communicate()[0], end="", flush=True)
        if box.returncode == NO_WORLD:
            # the others stand on the same machine
            for other in boxes:
                other.kill()
            return NO_WORLD
        worst = max(worst, abs(box.returncode))
    return worst


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    main()

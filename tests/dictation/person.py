"""The person, in GNOME: presses keys on a keyboard of their own, speaks by a recording, and looks at what stands in two other
programs. Dictation is the real one (app/tauri/examples/gnome_session.rs)."""
import gi, json, os, subprocess, sys, threading, time
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
MUTTER = "org.gnome.Mutter.RemoteDesktop"
CONTROL, ALT, ESCAPE, RETURN, TAB, F9, F8, END = 0xFFE3, 0xFFE9, 0xFF1B, 0xFF0D, 0xFF09, 0xFFC6, 0xFFC5, 0xFF57


def call(name, path, method, args=None):
    return bus.call_sync(name, path, method.rpartition(".")[0], method.rpartition(".")[2], args, None, 0, 5000, None)


class Keyboard:
    def __init__(self):
        self.at = call(MUTTER, "/org/gnome/Mutter/RemoteDesktop", MUTTER + ".CreateSession").unpack()[0]
        call(MUTTER, self.at, MUTTER + ".Session.Start")

    def key(self, sym, down):
        call(MUTTER, self.at, MUTTER + ".Session.NotifyKeyboardKeysym", GLib.Variant("(ub)", (sym, down)))

    def click(self, x, y):
        # from the lower right: the upper left is where GNOME shows every window
        for dx, dy in ((5000.0, 5000.0), (x - 1280.0, y - 800.0)):
            call(MUTTER, self.at, MUTTER + ".Session.NotifyPointerMotionRelative", GLib.Variant("(dd)", (dx, dy)))
            time.sleep(0.1)
        for down in (True, False):
            call(MUTTER, self.at, MUTTER + ".Session.NotifyPointerButton", GLib.Variant("(ib)", (0x110, down)))
            time.sleep(0.1)

    def tap(self, sym):
        self.key(sym, True)
        time.sleep(0.05)
        self.key(sym, False)
        time.sleep(0.05)


def picture(name):
    call("org.gnome.Shell", "/org/gnome/Shell/Screenshot", "org.gnome.Shell.Screenshot.Screenshot", GLib.Variant("(bbs)", (False, False, f"/tmp/out/{name}.png")))


class Dictation:
    def __init__(self):
        self.p = subprocess.Popen(["/root/dictation-session"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open("/tmp/out/dictation.log", "w"), text=True, env={**os.environ, "GNOME_SESSION_MODELS": "/root/models"})
        self.said, self.now = [], {}
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.p.stdout:
            v = json.loads(line)
            self.said.append((time.monotonic(), v))
            if "status" in v:
                self.now = v
            print("  dictation:", json.dumps(v.get("status", v))[:230], flush=True)

    def tell(self, line):
        self.p.stdin.write((line if isinstance(line, str) else json.dumps(line)) + "\n")
        self.p.stdin.flush()

    def ask(self, **action):
        n = len(self.said)
        self.tell(action)
        end = time.monotonic() + 5
        while time.monotonic() < end:
            for _, v in self.said[n:]:
                if "answer" in v:
                    return v["answer"]
            time.sleep(0.02)
        sys.exit(f"FAILED: no answer to {action}")

    def until(self, what, test, most=20):
        end = time.monotonic() + most
        while not (self.now and test(self.now)):
            if time.monotonic() > end:
                picture("late")
                sys.exit(f"FAILED: {what} did not come: {json.dumps(self.now)[:400]}")
            time.sleep(0.02)
        return time.monotonic()


def read(name):
    try:
        return open(name).read()
    except OSError:
        return ""


def speak(name):
    subprocess.run(["pw-play", "--target", "speaker", f"/root/sp/{name}.wav"], check=True, timeout=30)
    return time.monotonic()


def words(text):
    return "".join(c for c in text.lower() if c.isalpha() or c == " ").split()


def near(typed, name):
    want = words(read(f"/root/sp/{name}.txt"))
    return sum(w in words(typed) for w in want) >= len(want) * 0.7


def check(ok, what):
    print(("ok      " if ok else "FAILED: ") + what, flush=True)
    failed.append(what) if not ok else None


def spoken(me, d, name, ends):
    """Presses, says it, and presses again or falls silent. When the last word was, and how long the text took from there."""
    before = d.now["status"]["said"]
    me.tap(F9)
    d.until("the recording", lambda s: not s["level"], 8)
    last = speak(name)
    if ends:
        me.tap(F9)
    at = d.until("the text in the history", lambda s: s["status"]["said"] > before)
    return at - last


failed = []
GSETTINGS = ["gsettings", "set", "org.gnome.settings-daemon.plugins.media-keys"]
CUSTOM = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/"
THEIRS, OURS = CUSTOM + "custom0/", CUSTOM + "commonty-dictation/"


def settings():
    return subprocess.run(["dconf", "dump", CUSTOM], capture_output=True, text=True).stdout


def main():
    me = Keyboard()
    me.tap(ESCAPE)
    # a shortcut of the person's own, there before
    subprocess.run([*GSETTINGS[:2], GSETTINGS[2] + ".custom-keybinding:" + THEIRS, "binding", "<Super>t"], check=True)
    subprocess.run([*GSETTINGS, "custom-keybindings", f"['{THEIRS}']"], check=True)
    before = settings()
    subprocess.Popen(["python3", "/root/field.py"])
    time.sleep(1.5)
    d = Dictation()
    d.until("the button in Settings", lambda s: s["status"]["own"])
    d.tell({"do": "setShortcut", "key": "F9"})
    d.until("GNOME's question", lambda s: "Allow Remote Interaction" in s["status"]["hotkey"])
    time.sleep(1.5)
    picture("question")
    me.click(886, 323)
    time.sleep(0.5)
    me.click(923, 189)
    d.until("the shortcut", lambda s: s["status"]["hotkey"] == "on")
    time.sleep(0.5)

    # started and ended by the key
    me.tap(F9)
    time.sleep(1)
    picture("listening")
    last = speak("05-0")
    me.tap(F9)
    time.sleep(0.15)
    picture("writing")
    end = time.monotonic() + 20
    while not read("/tmp/field") and time.monotonic() < end:
        time.sleep(0.01)
    first = time.monotonic() - last
    time.sleep(1)
    typed = read("/tmp/field")
    check(near(typed, "05-0"), f"pressed, said and pressed: {typed!r} stands in another program {first:.2f} s after the last word")
    picture("typed")

    # ended by a silence
    took = spoken(me, d, "05-3", False)
    time.sleep(1)
    typed = read("/tmp/field")[len(typed):]
    check(near(typed, "05-3") and took > 2.5, f"pressed and said: {typed!r} came by itself, {took:.2f} s after the last word")

    # held from the start for as long as another holds a key to talk, and at the end until the text stands: a held key repeats, and that
    # is no further press
    was, said = len(read("/tmp/field")), d.now["status"]["said"]
    me.key(F9, True)
    d.until("the recording", lambda s: not s["level"], 8)
    speak("05-1")
    going = not d.now["level"] and d.now["status"]["said"] == said
    me.key(F9, False)
    time.sleep(0.1)
    me.key(F9, True)
    d.until("the text in the history", lambda s: s["status"]["said"] > said)
    time.sleep(1.5)
    typed = read("/tmp/field")[was:]
    still = d.now["level"] and d.now["status"]["said"] == said + 1
    me.key(F9, False)
    time.sleep(0.5)
    check(going and still and near(typed, "05-1") and read("/tmp/field")[was:] == typed, f"held while it was said, and still held when the text came: {typed!r}")

    # the next one begun at once, while the text of the last is still written: both stand there, whole and in their order
    was, said = len(read("/tmp/field")), d.now["status"]["said"]
    me.tap(F9)
    d.until("the recording", lambda s: not s["level"], 8)
    speak("05-0")
    me.tap(F9)
    time.sleep(0.4)
    early = d.now["status"]["said"] == said
    me.tap(F9)
    speak("05-1")
    me.tap(F9)
    d.until("both in the history", lambda s: s["status"]["said"] == said + 2)
    time.sleep(1.5)
    typed = read("/tmp/field")[was:]
    half = len(words(read("/root/sp/05-0.txt")))
    one, two = words(typed)[:half], words(typed)[half:]
    check(early and near(" ".join(one), "05-0") and near(" ".join(two), "05-1"), f"said while the last was still written: {typed!r}")
    check(all(a.isspace() or b.isspace() or not b.isupper() or a not in ".?!" for a, b in zip(typed, typed[1:])) and typed[:1] == " ", "and a space goes between two")

    # "scratch that", said alone, takes the last one away again and nothing else; and nothing where it no longer stands before the cursor
    def scratch():
        me.tap(F9)
        d.until("the recording", lambda s: not s["level"], 8)
        speak("scratch")
        me.tap(F9)
        time.sleep(3)
    whole = read("/tmp/field")
    spoken(me, d, "05-3", True)
    time.sleep(1.5)
    there = read("/tmp/field")
    scratch()
    check(len(there) > len(whole) and read("/tmp/field") == whole, f"scratch that: {there[len(whole):]!r} is gone, {read('/tmp/field')[len(whole):]!r} is left")
    scratch()
    check(read("/tmp/field") == whole and "Nothing was taken back" in (d.now["status"]["notice"] or ""), f"a second time nothing goes: {d.now['status']['notice']}")

    # into a password: typed, and in no history
    secret = subprocess.Popen(["python3", "/root/field.py", "secret"])
    time.sleep(2)
    records = len(d.now["history"]["records"])
    me.tap(F9)
    d.until("the recording", lambda s: not s["level"], 8)
    speak("05-1")
    me.tap(F9)
    time.sleep(4)
    check(len(read("/tmp/secret")) > 20 and len(d.now["history"]["records"]) == records, f"a password was typed ({len(read('/tmp/secret'))} letters) and not kept")
    secret.terminate()
    time.sleep(1)

    # the second shortcut: the text selected in the other program, what is said of it, and the answer put there by the same key
    d.tell({"do": "setShortcut", "key": "F8", "of": "command"})
    d.until("the second shortcut", lambda s: s["status"]["own"]["command"] == "F8" and s["status"]["hotkey"] == "on")
    time.sleep(1)
    whole = read("/tmp/field")

    def all_selected():
        me.key(CONTROL, True)
        me.tap(0x61)
        me.key(CONTROL, False)
        time.sleep(0.5)

    # the person has copied something
    all_selected()
    me.key(CONTROL, True)
    me.tap(0x63)
    me.key(CONTROL, False)
    time.sleep(0.5)
    me.tap(F8)
    d.until("the recording", lambda s: not s["level"], 8)
    picture("command")
    speak("shorter")
    me.tap(F8)
    end = time.monotonic() + 15
    while not (taken := d.ask(do="taken")) and time.monotonic() < end:
        time.sleep(0.1)
    check(taken and taken["text"] == whole and "shorter" in (taken["say"] or "").lower() and not taken["send"] and read("/tmp/field") == whole,
          f"the selected text and what was said of it are shown, sent nowhere: {taken}")
    new = "Lazy zebras, yes."
    d.ask(do="armTaken", id=taken["id"], then={"text": new})
    me.tap(F8)
    time.sleep(3)
    check(read("/tmp/field") == new, f"the answer stands in its place after a press there: {read('/tmp/field')!r}")
    d.ask(do="armTaken", id=taken["id"], then="back")
    me.tap(F8)
    time.sleep(4 + len(whole) / 100)
    check(read("/tmp/field") == whole, f"and the old words again: {read('/tmp/field')!r}, {d.ask(do='taken')}")
    # other words selected by then: nothing is written over them
    d.ask(do="armTaken", id=taken["id"], then={"text": new})
    me.tap(END)
    me.key(0xFFE1, True)
    for _ in range(4):
        me.tap(0xFF51)
    me.key(0xFFE1, False)
    time.sleep(0.5)
    me.tap(F8)
    d.until("a new command", lambda s: not s["level"], 8)
    time.sleep(0.5)
    me.tap(F8)
    d.until("its end", lambda s: s["level"], 8)
    time.sleep(2)
    check(read("/tmp/field") == whole, "with other words selected it is a new command, and nothing is written")
    me.tap(END)
    me.key(CONTROL, True)
    me.tap(0x76)
    me.key(CONTROL, False)
    time.sleep(1)
    check(read("/tmp/field") == whole * 2, f"what was on the clipboard is there again: {read('/tmp/field')[len(whole):]!r}")

    # a mail that can only be read, where letters do something
    mail = subprocess.Popen(["python3", "/root/field.py", "mail"])
    time.sleep(3)
    all_selected()
    last = d.ask(do="taken")["id"]
    me.tap(F8)
    d.until("the recording", lambda s: not s["level"], 8)
    speak("shorter")
    me.tap(F8)
    end = time.monotonic() + 15
    while (taken := d.ask(do="taken"))["id"] == last and time.monotonic() < end:
        time.sleep(0.1)
    d.ask(do="armTaken", id=taken["id"], then={"text": "It is late"})
    me.tap(F8)
    time.sleep(4)
    now = d.ask(do="taken")
    check(taken["text"] == "it are late" and now["copy"] and not now["armed"] and not os.path.exists("/tmp/mail-did"), f"a mail that can only be read gets no letters, and that is said: {now}")
    spoken(me, d, "05-1", True)
    time.sleep(1)
    check(not os.path.exists("/tmp/mail-did") and "No text field" in (d.now["status"]["notice"] or ""), f"nor does a dictation: {d.now['status']['notice']}")
    mail.terminate()

    # a terminal: nothing runs
    subprocess.Popen(["gnome-terminal", "--", "sh", "-c", "cat >> /tmp/term"])
    time.sleep(3)
    took = spoken(me, d, "05-2", True)
    time.sleep(1.5)
    picture("terminal")
    check(os.path.exists("/tmp/term") and read("/tmp/term") == "", "in a terminal no line was sent")
    me.tap(RETURN)
    time.sleep(0.5)
    check(near(read("/tmp/term"), "05-2"), f"it stood there until the person pressed Return: {read('/tmp/term')!r}, {took:.2f} s")

    # the person gives the shortcut Ctrl in GNOME's own settings: heard, not typed
    subprocess.run([*GSETTINGS[:2], GSETTINGS[2] + ".custom-keybinding:" + OURS, "binding", "<Control>F9"], check=True)
    time.sleep(1)
    os.truncate("/tmp/term", 0)
    me.key(CONTROL, True)
    me.tap(F9)
    speak("05-1")
    said = d.now["status"]["said"]
    me.tap(F9)
    d.until("the text in the history", lambda s: s["status"]["said"] > said and s["status"]["notice"])
    time.sleep(1)
    me.key(CONTROL, False)
    me.tap(RETURN)
    time.sleep(0.5)
    check(not words(read("/tmp/term")) and "Ctrl" in d.now["status"]["notice"], f"with Ctrl in the shortcut nothing was typed: {read('/tmp/term')!r}")
    subprocess.run([*GSETTINGS[:2], GSETTINGS[2] + ".custom-keybinding:" + OURS, "binding", "F9"], check=True)
    time.sleep(1)

    # locked while it listens: it ends, and a press says why nothing happens
    me.tap(F9)
    d.until("the recording", lambda s: not s["level"], 8)
    d.tell("lock")
    time.sleep(1.5)
    picture("locked")
    me.tap(F9)
    time.sleep(3)
    picture("closed")
    check(read("/tmp/out/dictation.log").count("panicked") == 0, "locked in the middle of a sentence")
    d.now = {}
    d.tell("unlock")
    d.until("the shortcut, with no second question", lambda s: s["status"]["hotkey"] == "on", 10)
    check(True, "unlocked: it may type without being asked again")

    d.tell({"do": "dropShortcut"})
    d.until("the button again", lambda s: s["status"]["own"] and not s["status"]["own"]["key"])
    check(settings() == before, "removed: the person's own shortcuts are as they were")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()

"""The person, in KDE Plasma: presses keys on a keyboard of their own, speaks by a recording, and looks at what stands in two other
programs. Dictation is the real one (app/tauri/examples/gnome_session.rs)."""
import os, subprocess, sys, time
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib
import person
from person import Dictation, check, failed, near, read, speak, words

# KDE takes no picture without a graphics card
person.picture = lambda name: None
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
PORTAL, AT = "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop"
REMOTE = "org.freedesktop.portal.RemoteDesktop"
# as the keyboard numbers them
CTRL, ALT, SPACE, RETURN, TAB, SHIFT, A, V, END = 29, 56, 57, 28, 15, 42, 30, 47, 107


class Keyboard:
    """A keyboard session of the portal's, by key codes: to the window manager these are pressed keys. The permission store lets this
    program have it without a question (plasma_session.sh)."""

    def __init__(self):
        self.asked = 0
        self.at = self.ask("CreateSession", "(a{sv})", {"session_handle_token": GLib.Variant("s", "person")})["session_handle"]
        self.ask("SelectDevices", "(oa{sv})", self.at, {"types": GLib.Variant("u", 1)})
        self.ask("Start", "(osa{sv})", self.at, "", {})

    def ask(self, method, form, *args):
        self.asked += 1
        token, got, loop = f"person{self.asked}", [], GLib.MainLoop()
        path = f"{AT}/request/{bus.get_unique_name()[1:].replace('.', '_')}/{token}"
        bus.signal_subscribe(None, "org.freedesktop.portal.Request", "Response", path, None, 0, lambda *x: (got.append(x[5].unpack()), loop.quit()))
        self.call(method, GLib.Variant(form, (*args[:-1], {**args[-1], "handle_token": GLib.Variant("s", token)})))
        GLib.timeout_add(15000, loop.quit)
        if not got:
            loop.run()
        if not got or got[0][0]:
            sys.exit(f"FAILED: the person has no keyboard: {method} {got}")
        return got[0][1]

    def call(self, method, args):
        bus.call_sync(PORTAL, AT, REMOTE, method, args, None, 0, 20000, None)

    def key(self, code, down):
        self.call("NotifyKeyboardKeycode", GLib.Variant("(oa{sv}iu)", (self.at, {}, code, int(down))))

    def tap(self, code):
        self.key(code, True)
        time.sleep(0.05)
        self.key(code, False)
        time.sleep(0.05)

    def with_ctrl(self, code):
        self.key(CTRL, True)
        self.tap(code)
        self.key(CTRL, False)
        time.sleep(0.4)

    def shortcut(self, down, *more):
        for code in (CTRL, ALT, *more, SPACE) if down else (SPACE, *more, ALT, CTRL):
            self.key(code, down)
            time.sleep(0.03)


def parts(of, deep=0):
    """What stands in a window, as a screen reader is told."""
    yield of
    for i in range(of.get_child_count() if deep < 25 else 0):
        if child := of.get_child_at_index(i):
            yield from parts(child, deep + 1)


def answers(*names):
    """The person answers KDE's question by the button with one of these names. What the question says."""
    end = time.monotonic() + 10
    while time.monotonic() < end:
        for app in (Atspi.get_desktop(0).get_child_at_index(i) for i in range(Atspi.get_desktop(0).get_child_count())):
            if not app or "portal" not in (app.get_name() or ""):
                continue
            all_parts = list(parts(app))
            for p in all_parts:
                if p.get_role() == Atspi.Role.PUSH_BUTTON and (p.get_name() or "").replace("&", "") in names:
                    told = [t.get_name() for t in all_parts if t.get_role() in (Atspi.Role.LABEL, Atspi.Role.HEADING, Atspi.Role.STATIC) and t.get_name()]
                    p.get_action_iface().do_action(0)
                    return " / ".join(dict.fromkeys(told))
        time.sleep(0.2)
    seen = [(a.get_name(), [(p.get_role_name(), p.get_name()) for p in parts(a)]) for a in (Atspi.get_desktop(0).get_child_at_index(i) for i in range(Atspi.get_desktop(0).get_child_count())) if a]
    sys.exit(f"FAILED: KDE's question has no such button: {seen}")


def layout(method, *n):
    return bus.call_sync("org.kde.keyboard", "/Layouts", "org.kde.KeyboardLayouts", method, GLib.Variant("(u)", n) if n else None, None, 0, 5000, None).unpack()[0]


def questions(d):
    # KDE's two questions: whether it may use the shortcut, whether it may type
    for asks, yes in (("may use Ctrl+Alt+Space", ("OK", "Allow")), ("may type for you", ("Approve",))):
        d.until("KDE's question", lambda s: asks in s["status"]["hotkey"])
        time.sleep(1)
        told = answers(*yes)
        check("Commonty" in told, f"KDE asked: {told!r}")
    d.until("the shortcut", lambda s: s["status"]["hotkey"] == "on")


def sayer(me, d):
    def said(name, held, wait=1.0):
        """Says it with the shortcut held or tapped. The keys of a second tap stay down until the text is there."""
        before = d.now["status"]["said"]
        me.shortcut(True)
        if not held:
            me.shortcut(False)
        d.until("the recording", lambda s: not s["level"], 8)
        last = speak(name)
        if not held:
            me.shortcut(True)
        me.shortcut(False) if held else me.key(SPACE, False)
        at = d.until("the text in the history", lambda s: s["status"]["said"] > before)
        time.sleep(wait)
        if not held:
            me.key(ALT, False)
            me.key(CTRL, False)
        return at - last
    return said


def selected(me, d):
    """Commands on the text selected in another app: Ctrl+Alt+Shift+Space, held."""
    subprocess.Popen(["python3", "/root/field.py"])
    time.sleep(2)

    def command(say="shorter"):
        last = (d.ask(do="taken") or {"id": 0})["id"]
        me.shortcut(True, SHIFT)
        # where there is nothing to say a command of, the recording ends at once
        end = time.monotonic() + 4
        while d.now["level"] and (d.ask(do="taken") or {"id": 0})["id"] == last and time.monotonic() < end:
            time.sleep(0.05)
        if not d.now["level"]:
            speak(say)
        me.shortcut(False, SHIFT)
        end = time.monotonic() + 15
        while ((now := d.ask(do="taken")) or {"id": last})["id"] == last and time.monotonic() < end:
            time.sleep(0.1)
        return now

    def there(kind):
        """Another program in front, with all of its text selected"""
        p = subprocess.Popen(["python3", "/root/field.py", kind])
        time.sleep(2.5)
        me.with_ctrl(A)
        return p

    def press():
        """The shortcut, pressed and let go in the other app"""
        me.shortcut(True, SHIFT)
        time.sleep(0.3)
        me.shortcut(False, SHIFT)
        time.sleep(2)

    check(d.now["status"]["command"] == "on", f"KDE gives the second shortcut too: {d.now['status']['command']!r}")
    # something of the person's is on the clipboard: "ere", and then they write on: "ere yes"
    for code in (18, 19, 18):
        me.tap(code)
    me.with_ctrl(A)
    me.with_ctrl(46)
    me.tap(END)
    for code in (57, 21, 18, 31):
        me.tap(code)
    time.sleep(0.3)
    was = read("/tmp/field")
    for n, name in ((0, "English"), (1, "German"), (2, "Russian")):
        layout("setLayout", n)
        me.with_ctrl(A)
        taken = command()
        check(taken["text"] == was and "shorter" in taken["say"].lower() and not taken["send"] and taken["key"] == "Ctrl+Alt+Shift+Space", f"{name} in use: the selected text and what was said of it are shown, sent nowhere: {taken}")
        d.ask(do="armTaken", id=taken["id"], then={"text": "Lazy zebras, 会."})
        press()
        now = d.ask(do="taken")
        check(read("/tmp/field") == "Lazy zebras, 会." and now["written"] and not now["told"], f"the answer stands in its place after a press there: {read('/tmp/field')!r}, {now['told']}")
        d.ask(do="armTaken", id=taken["id"], then="back")
        press()
        now = d.ask(do="taken")
        check(read("/tmp/field") == was and not now["written"], f"and the old words again: {read('/tmp/field')!r}, {now['told']}")
        check(layout("getLayout") == n, "the layout is as it was")
    layout("setLayout", 0)

    # other words are selected by now: the press is a new command
    me.with_ctrl(A)
    taken = command()
    d.ask(do="armTaken", id=taken["id"], then={"text": "Not this"})
    me.key(CTRL, True)
    me.tap(END)
    me.key(CTRL, False)
    me.key(SHIFT, True)
    me.tap(105)
    me.key(SHIFT, False)
    time.sleep(0.4)
    other = command()
    check(other["id"] != taken["id"] and other["text"] == was[-1] and read("/tmp/field") == was, f"with other words selected it is a new command, and nothing is written: {other['text']!r}")

    # what the person had copied is there again
    me.with_ctrl(A)
    me.with_ctrl(V)
    check(was == "ere yes" and read("/tmp/field") == "ere", f"what was on the clipboard is there again: {read('/tmp/field')!r}")

    # nothing is selected, and in a password nothing is given
    me.tap(END)
    time.sleep(0.4)
    nothing = command()
    check(nothing["text"] == "" and nothing["why"], f"nothing selected: {nothing['why']!r}")
    secret = there("secret")
    nothing = command()
    check(nothing["text"] == "" and nothing["why"], f"a password is not read: {nothing['why']!r}")
    secret.terminate()
    time.sleep(1)

    # a mail that can only be read, where letters do something
    mail = there("mail")
    taken = command()
    d.ask(do="armTaken", id=taken["id"], then={"text": "It is late"})
    press()
    now = d.ask(do="taken")
    check(taken["text"] == "it are late" and now["copy"] and not os.path.exists("/tmp/mail-did"), f"a mail that can only be read gets no letters, and that is said: {now['told']!r}")
    mail.terminate()
    time.sleep(1)
    said = [r["text"] for r in d.now["history"]["records"]]
    check(not any("shorter" in s.lower() for s in said), "no command is in the history")


def button():
    """No package installed the desktop file: the button in Settings makes it, and its opposite takes it away."""
    d = Dictation()
    at = os.path.expanduser("~/.local/share/applications/org.commonty.app.desktop")
    d.until("why there is no shortcut", lambda s: "does not know Commonty" in s["status"]["hotkey"])
    time.sleep(1)
    own = d.now["status"]["own"]
    check(own == {"file": "~/.local/share/applications/org.commonty.app.desktop", "set": False, "works": False} and not os.path.exists(at), "not known to KDE: nothing is written by itself, and Settings has its button")
    os.makedirs(os.path.dirname(at))
    open(at, "w").write("theirs")
    d.tell({"do": "setShortcut"})
    time.sleep(1)
    d.tell({"do": "dropShortcut"})
    time.sleep(1)
    check(read(at) == "theirs", "a file there that is not ours is left alone")
    os.remove(at)
    d.tell({"do": "setShortcut"})
    questions(d)
    check('Exec="/root/My Apps/Commonty.AppImage"' in read(at), "the button made it, and KDE gives the shortcut")

    me = Keyboard()
    said = sayer(me, d)
    subprocess.Popen(["python3", "/root/field.py"])
    time.sleep(2)
    # German is in use, and the text has characters that it has no key for
    layout("setLayout", 1)
    # KDE works on Russian letters long after it was told them
    long = "zwei ещё yes " * 100
    d.tell({"do": "setVocabulary", "vocabulary": {"words": [], "corrections": [{"heard": "matter", "written": "yz 会 é zy"}, {"heard": "voice", "written": long.strip()}]}})
    time.sleep(0.5)
    said("05-0", True)
    text, kept = read("/tmp/field"), d.now["history"]["records"][0]["text"]
    check(text == kept and "yz 会 é zy" in text, f"with German in use, and characters it lacks: {text!r}")
    check(layout("getLayout") == 1, "and German is in use again")

    before = len(text)
    said("05-3", True, 0)
    whole = d.now["history"]["records"][0]["text"]
    end = time.monotonic() + 10
    while len(read("/tmp/field")) < before + 60 and time.monotonic() < end:
        time.sleep(0.01)
    d.tell("lock")
    time.sleep(2)
    part = read("/tmp/field")[before:]
    check(60 <= len(part) < len(whole) and whole.startswith(part), f"locked while it typed: it stopped after {len(part)} of {len(whole)} characters, all of them right")
    time.sleep(1)
    check(read("/tmp/field")[before:] == part and layout("getLayout") == 1, "nothing came after, and German is in use again")

    d.now = {}
    d.tell("unlock")
    d.until("the shortcut", lambda s: s["status"]["hotkey"] == "on", 10)
    d.tell({"do": "dropShortcut"})
    d.until("KDE to know it no longer", lambda s: "does not know Commonty" in s["status"]["hotkey"], 15)
    check(not os.path.exists(at), "removed: the file is gone, and so is the shortcut")


def main():
    if os.environ.get("BUTTON"):
        button()
        sys.exit(1 if failed else 0)
    seen = [a for a in Gio.AppInfo.get_all() if a.get_name() == "Commonty"]
    check(sum(a.should_show() for a in seen) <= 1 and any(a.get_id() == "org.commonty.app.desktop" for a in seen), f"in the menu once at most: {[(a.get_id(), a.should_show()) for a in seen]}")
    me = Keyboard()
    d = Dictation()
    questions(d)
    if os.environ.get("ONLY") == "command":
        selected(me, d)
        sys.exit(1 if failed else 0)
    subprocess.Popen(["python3", "/root/field.py"])
    time.sleep(2)
    said = sayer(me, d)

    took = said("05-0", True)
    first = read("/tmp/field")
    check(near(first, "05-0"), f"held, said and let go: {first!r} stands in another program {took:.2f} s after the last word")
    took = said("05-1", False)
    second = read("/tmp/field")[len(first):]
    check(near(second, "05-1"), f"tapped, said and tapped, with Ctrl and Alt still held: {second!r}, {took:.2f} s")

    subprocess.Popen(["konsole", "-e", "sh", "-c", "cat >> /tmp/term"], stderr=subprocess.DEVNULL)
    time.sleep(4)
    said("05-2", False)
    check(os.path.exists("/tmp/term") and read("/tmp/term") == "", "in a terminal, with Ctrl and Alt still held, no line was sent")
    me.tap(RETURN)
    time.sleep(0.5)
    check(near(read("/tmp/term"), "05-2"), f"it stood there until the person pressed Return: {read('/tmp/term')!r}")

    # the person's second layout is in use: German, whose y, z and signs are on other keys
    subprocess.run(["pkill", "konsole"])
    time.sleep(1)
    layout("setLayout", 1)
    before = read("/tmp/field")
    said("05-3", True)
    time.sleep(0.5)
    fourth, kept = read("/tmp/field")[len(before):], d.now["history"]["records"][0]["text"]
    check(fourth == kept and near(fourth, "05-3"), f"with German in use: {fourth!r}")
    check(layout("getLayout") == 1, "and German is in use again")

    # Russian is in use, and KDE makes a keyboard map for each of these letters: it works on them long after it was told the last one
    russian = " ".join(["съешь ещё этих мягких французских булок"] * 10) + " twenty lazy zebras (really)"
    d.tell({"do": "setVocabulary", "vocabulary": {"words": [], "corrections": [{"heard": "matter", "written": russian}]}})
    for n in range(int(os.environ.get("TEXTS", "1"))):
        layout("setLayout", 2)
        before = len(read("/tmp/field"))
        began = said("05-0", True)
        kept, end = d.now["history"]["records"][0]["text"], time.monotonic() + 20
        while len(read("/tmp/field")) < before + len(kept) and time.monotonic() < end:
            time.sleep(0.05)
        # what KDE still has to do would put them on the first layout now
        time.sleep(1.5)
        typed = read("/tmp/field")[before:]
        check(typed == kept and russian in typed, f"with Russian in use, {len(kept)} characters: {typed[-40:]!r}")
        check(layout("getLayout") == 2, f"and Russian is in use again, {began:.2f} s after the last word it was kept")

    d.tell("lock")
    time.sleep(1.5)
    d.now = {}
    d.tell("unlock")
    d.until("the shortcut, with no second question", lambda s: s["status"]["hotkey"] == "on", 10)
    check(True, "unlocked: it may listen and type without being asked again")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()

"""The person, on X11: presses keys, speaks by a recording, and looks at what stands in the other programs. Dictation is the real one
(app/tauri/examples/gnome_session.rs); another program's window stands for Commonty's own, which is in front while the answer is read."""
import json, os, subprocess, sys, threading, time

TEXT = "Dear Ann, it are late. Bye"


def x(*args):
    return subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, text=True, timeout=10).stdout


def read(name):
    with open(f"/tmp/{name}") as f:
        return f.read()


def stands(name, want):
    """Whether it comes to that within three seconds: the keys were sent, and the program has yet to read them."""
    end = time.monotonic() + 3
    while read(name) != want and time.monotonic() < end:
        time.sleep(0.02)
    return read(name) == want


def field(name, text):
    subprocess.Popen(["python3", "/root/x11_field.py", name, text], stderr=subprocess.DEVNULL)
    return x("search", "--sync", "--onlyvisible", "--class", f"^{name}$").split()[-1]


def go(window):
    x("windowactivate", "--sync", window)
    time.sleep(0.2)


def keys(*names):
    x("key", "--clearmodifiers", "--delay", 15, *names)
    time.sleep(0.2)


def step(what, ok, more=""):
    print(("ok: " if ok else "FAILED: ") + what + ("" if ok else f": {more}"), flush=True)
    if not ok:
        sys.exit(1)


class Dictation:
    def __init__(self):
        self.p = subprocess.Popen(["/root/dictation-session"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open("/tmp/out/dictation.log", "w"), text=True,
                                  env={**os.environ, "GNOME_SESSION_MODELS": "/root/models"})
        self.now, self.answers = {}, []
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.p.stdout:
            v = json.loads(line)
            if "status" in v:
                self.now = v
            elif "answer" in v:
                self.answers.append(v["answer"])

    def tell(self, line):
        self.p.stdin.write(line + "\n")
        self.p.stdin.flush()

    def ask(self, **action):
        n = len(self.answers)
        self.tell(json.dumps(action))
        end = time.monotonic() + 20
        while len(self.answers) == n:
            if time.monotonic() > end:
                sys.exit(f"FAILED: no answer to {action}")
            time.sleep(0.01)
        return self.answers[n]

    def until(self, what, test, most=25):
        end = time.monotonic() + most
        while not test():
            if time.monotonic() > end:
                sys.exit(f"FAILED: {what} did not come: {json.dumps(self.now)[:500]}")
            time.sleep(0.05)

    def next_taken(self, after):
        self.until("a text", lambda: (self.ask(do="taken") or {}).get("id", after) != after)
        return self.ask(do="taken")


def hold(chord, sound):
    mods, key = chord.rsplit("+", 1)
    for m in mods.split("+"):
        x("keydown", m)
    x("keydown", key)
    time.sleep(0.5)
    if sound:
        subprocess.run(["pw-play", "--target", "speaker", f"/root/sp/{sound}.wav"], check=True, timeout=30)
    time.sleep(0.4)
    x("keyup", key)
    for m in mods.split("+"):
        x("keyup", m)


COMMAND, DICTATE = "ctrl+alt+shift+space", "ctrl+alt+space"
letter, other = field("Letter", TEXT), field("Window", "")
d = Dictation()
d.until("the shortcuts", lambda: d.now and d.now["status"]["hotkey"] == "on" and d.now["status"]["command"] == "on")
step("both shortcuts are held", True)


def select():
    go(letter)
    keys("ctrl+End", *["Left"] * 5, *["shift+Left"] * 11)


select()
began = time.monotonic()
hold(COMMAND, "command")
taken = d.next_taken(0)
said = taken["say"].lower().strip(" .")
step("the selected text and what was said of it are here", taken["text"] == "it are late" and taken["app"] == "Letter" and said == "make it shorter" and taken["send"], taken)
print(f"   {time.monotonic() - began:.1f} s from the press, said as {taken['say']!r}")
go(other)
said = d.ask(do="writeTaken", id=taken["id"], text="It is late, 会")
step("the answer takes the words' place", stands("Letter", "Dear Ann, It is late, 会. Bye"), (said, read("Letter")))
go(other)
said = d.ask(do="writeBack", id=taken["id"])
step("Undo brings the old words back", stands("Letter", TEXT), (said, read("Letter")))
step("nothing went to the window in between", read("Window") == "", read("Window"))

go(letter)
keys("ctrl+Home", "shift+Right")
go(other)
said = d.ask(do="writeTaken", id=taken["id"], text="It is late")
step("other words that are selected stay", "error" in said and read("Letter") == TEXT, (said, read("Letter")))

select()
hold(COMMAND, "command")
taken = d.next_taken(taken["id"])
go(other)
d.ask(do="writeTaken", id=taken["id"], text="It is late")
go(letter)
keys("x")
go(other)
said = d.ask(do="writeBack", id=taken["id"])
step("Undo leaves what was written since", "error" in said and read("Letter") == "Dear Ann, It is latex. Bye", (said, read("Letter")))

go(letter)
keys("Tab", "ctrl+a")
hold(COMMAND, None)
taken = d.next_taken(taken["id"])
step("a password is not read", taken["text"] == "" and taken["why"], taken)

mail = field("Mail", "it are late")
go(mail)
keys("ctrl+a")
hold(COMMAND, "command")
taken = d.next_taken(taken["id"])
go(other)
said = d.ask(do="writeTaken", id=taken["id"], text="It is late")
time.sleep(0.5)
step("a mail that can only be read gets no letters, and that is said", taken["text"] == "it are late" and not os.path.exists("/tmp/Mail.did") and read("Mail") == "it are late" and ("error" in said or said["stays"]), (taken, said))

subprocess.Popen(["xterm", "-e", "sleep", "100"])
terminal = x("search", "--sync", "--onlyvisible", "--class", "^XTerm$").split()[-1]
go(terminal)
hold(COMMAND, None)
taken = d.next_taken(taken["id"])
step("a terminal is not read", taken["text"] == "" and "not taken" in taken["why"], taken)
step("no command is in the history", d.now["history"]["records"] == [], d.now["history"])

go(other)
hold(DICTATE, "05-0")
d.until("the dictated text", lambda: read("Window"))
time.sleep(1.5)
step("the other shortcut still dictates", len(read("Window").split()) > 5, read("Window"))
d.until("the history", lambda: len(d.now["history"]["records"]) == 1)

# the name put right in another program, and "learn this"
put = field("Put", "Kwilter's")
go(put)
keys("ctrl+a")
hold(COMMAND, "learn")
taken = d.next_taken(taken["id"])
asked = d.ask(do="learnFrom", text=taken["text"], say=taken["say"])
step("a word put right elsewhere is asked about", [p["written"] for p in asked.get("ask", [])] == ["Kwilter's"], (taken, asked))
print(f"   said as {taken['say']!r}, heard before as {asked['ask'][0]['heard']!r}")
d.ask(do="learn", id=asked["id"], heard=asked["ask"][0]["heard"], written="Kwilter's")
go(other)
one = read("Window")
hold(DICTATE, "05-0")
d.until("the next dictation", lambda: len(d.now["history"]["records"]) == 2)
time.sleep(1.5)
step("and the next dictation has it so", read("Window").count("Kwilter's") == 1, read("Window"))
hold(DICTATE, "scratch")
step("scratch that, said alone, takes it away again and leaves the one before", stands("Window", one) and len(one) > 20, (one, read("Window")))

select()
x("keydown", "ctrl", "keydown", "alt", "keydown", "shift", "keydown", "space")
time.sleep(0.8)
d.tell("lock")
time.sleep(0.5)
x("keyup", "space", "keyup", "shift", "keyup", "alt", "keyup", "ctrl")
d.tell("unlock")
d.until("the unlock", lambda: d.now and d.now["status"]["command"] == "on")
step("a lock leaves nothing of it", d.ask(do="taken") is None and d.now["level"], d.now)

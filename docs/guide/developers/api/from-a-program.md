---
title: Call it from a program
section: Programs
order: 271
description: Run the commonty command from Python or any language, read its answer, and handle its errors.
---

Any language that can run a command can use Commonty. These examples are in Python and need nothing installed beside it.

They use a repository `garden`:

```sh
git init -q -b main garden && cd garden
git commit -q --allow-empty -m "Start" && git push -q commonty://ann/garden main
```

## Get an answer as JSON

`commonty issue`, `pr` and `queue` answer in JSON:

```sh
cat > issues.py <<'EOF'
import json
import subprocess


class CommontyError(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


def commonty(*args):
    done = subprocess.run(["commonty", *args], capture_output=True, text=True)
    if done.returncode == 0:
        return json.loads(done.stdout)
    # the last line: the command may have said it was waiting before
    error = json.loads(done.stderr.strip().splitlines()[-1])["error"]
    raise CommontyError(error["code"], error["message"])


commonty("issue", "create", "garden", "--title", "Beans need water")
for issue in commonty("issue", "list", "garden")["items"]:
    print(issue["number"], issue["title"])

try:
    commonty("issue", "view", "garden", "99")
except CommontyError as e:
    print(e.code)
EOF
python3 issues.py
```

```text
1 Beans need water
not_found
```

Pass the arguments as a list, as here, and never as one string for a shell. Then a title with quotes or a `;` in it is only a title.

## Read lines

The other commands print lines for people, with the parts two spaces apart. [Commands](../cli/index.md) says what each prints.

```sh
cat > files.py <<'EOF'
import pathlib
import subprocess

pathlib.Path("may.txt").write_text("Sow beans\n")
subprocess.run(["commonty", "files", "put", "may.txt", "plans/may.txt"], check=True)

listed = subprocess.run(["commonty", "files", "list", "plans/"], capture_output=True, text=True, check=True)
for line in listed.stdout.splitlines():
    # the name comes last, and may hold spaces
    size, day, time, name = line.split(maxsplit=3)
    print(name, size)
EOF
python3 files.py
```

```text
plans/may.txt 10
```

## When the app asks

The first time, the app asks whether the program may use the service, and the command waits for your answer. Risky steps, such as deleting, ask every time unless you chose otherwise. So:

- give the command time. Don't stop it after a few seconds;
- be there when a Python or Node program runs: it is asked about at every run;
- expect the code `locked` when nobody is there to unlock the app, and try again later.

An allowed interpreter would allow every script, so your answer for Python or Node holds for that run only, from an allowed terminal too. A shell script you start in a terminal counts as the terminal, which is asked about once.

## Let it do less

In the app, under **Settings**, **Developer settings**, each program has a level for each service it used: **Ask every time**, **Allow reads only**, **Allow, ask before risky steps** or **Allow everything**. Choose the least that works.

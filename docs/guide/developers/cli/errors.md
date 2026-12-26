---
title: Exit codes and errors
section: Command line
order: 213
description: What each exit code and error of the commonty command means, and what to do.
---

A script reads the exit code. A person reads the message on standard error.

## Exit codes

- `0`: done.
- `1`: not done. The message says why.
- `3`: the service is off for programs, or its app is off. Only you can change that, in the app.

`commonty computer ssh` ends with ssh's own code.

```sh
commonty files get nothing-here.txt; echo "exit code $?"
```

```text
commonty: no such file: nothing-here.txt
exit code 1
```

## A wrong option

An option the command doesn't have stops it before it does anything:

```sh
commonty files delete reports/june.csv --dryrun; echo "exit code $?"
```

```text
commonty: no option --dryrun here, so nothing was done: commonty files delete <name> [--dry-run]
exit code 1
```

After `--`, a word is a name even if it starts with a dash: `commonty files delete -- -old.txt`.

## Errors as JSON

`commonty pr`, `issue` and `queue` answer in JSON, on standard output when done and on standard error when not:

```sh
commonty issue view garden 7; echo "exit code $?"
```

```text
{"error":{"code":"not_found","message":"no such repository"}}
exit code 1
```

The `code` stays the same when the words change:

- `locked`: the app is locked. Unlock it and run the command again.
- `denied`: you said no, the program may only read, or the service is off.
- `not_found`: no such repository, issue or pull request.
- `refused`: a rule stopped it, such as a protected branch or a conflict.
- `failed`: anything else, such as the app not running. Read the message.

## Messages

- `Commonty is not running, or programs on this computer may not use it`: open the app, and turn on **Let programs on this computer use Commonty**.
- `Unlock Commonty to continue`: the command is waiting. Enter your PIN in the app. It waits up to 10 minutes.
- `Commonty is locked: unlock it to continue`: the same, for a command with no terminal, such as one a timer starts. It doesn't wait.
- `Waiting for you in the Commonty app`: the app has a question for you.
- `… may not use …: you said no in the Commonty app`: you chose **Deny**. That holds until the app locks.
- `this command is from another version of Commonty`: open a new terminal.
- `Commonty ended the connection`: the app locked, or you stopped the program, while the command ran. Check what was done before you run it again.

## In a script

- Send errors to a file with `2>`, so they don't mix with what you read.
- Run it from a terminal once first, so you can answer the app's question.
- A script run by Python or Node asks every time it runs, because allowing the interpreter would allow every script. Start it from an allowed terminal and the terminal's answer counts.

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
- `3`: the service is off for programs, or its app is off. Only you can change that, in the app. `commonty pr`, `issue` and `queue` end with 1 for this too.

`commonty computer ssh` ends with ssh's own code.

```sh
commonty photos list --from june; echo "exit code $?"
```

```text
commonty: june: a date is YYYY-MM-DD
exit code 1
```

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

With a [limited key](../api/limited-keys.md#a-key-for-repositories):

- `Commonty does not answer at …`: open the app and unlock it.
- `a key's id and secret are needed`: the key is wrong, has ended or was revoked.
- `this key may not …`: the key doesn't have that right, or isn't for that repository.
- `a key cannot do this`: no key does it. Run the command without one.

## In a script

- Send errors to a file with `2>`, so they don't mix with what you read.
- Run it from a terminal once first, so you can answer the app's question.
- A script run by Python or Node asks every time it runs, because allowing the interpreter would allow every script. A shell script you start in an allowed terminal does not ask again.

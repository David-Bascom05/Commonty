---
title: commonty queue
section: Command line
order: 223
description: The merge queue from a terminal, answered as JSON.
---

Turn a repository's merge queue on or off, and have it take its next step now.

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## queue

```text
commonty queue <repo> [run | on --checks a,b [--depth <n>] | off]
```

`run`, or nothing, has the queue take its next step now. `on` turns the queue on, or changes it. `off` turns it off.

- `--checks a,b`: The checks a queued pull request must pass, separated by commas. Needed with `on`.
- `--depth <n>`: How many pull requests it tests at once. 1, unless you say.

**Prints:** The app's answer, as JSON.

**Asks first:** `on` and `off`, every time. `run` changes things too, but does not ask.

## Exit codes

- `0`: done.
- `1`: not done. Standard error has one line of JSON, `{"error":{"code":…,"message":…}}`. The `code` is `locked`, `denied`, `not_found`, `refused` or `failed`; [Exit codes and errors](errors.md) says what each means.
- `3`: Git is off for programs, or its app is off. The JSON is the same.

---
title: Pin and update actions
description: See which ready-made steps your workflows use, and move them to a newer version.
---

An action is a ready-made step that a workflow uses. Each one is pinned to one commit, so it stays the same until you update it. An action is pinned by itself the first time a workflow uses it.

## Update one

1. Open your repository, then **Actions**, and go down to the list of actions.
2. Click **Look for updates**.
3. Each action with a newer version gets an update button. Click it to take that version.

Your next run uses it.

## Pin one before you use it

1. Click **Pin an action**.
2. In **Action**, type its address with a version after the `@`. For one on GitHub, start with `github.com/`.
3. Click **Pin**.

```
github.com/actions/checkout@v4
```

An action from GitHub is copied into a public repository of your own, and used from there. It shows as **GitHub copy**.

## If something goes wrong

- **Every action is up to date**: there is nothing newer.
- **No actions pinned yet**: no workflow of this repository has used one.
- The app says the address "is not a public GitHub repository": check the spelling. Private ones cannot be used.

## Related

- [See what your workflows did](runs.md)

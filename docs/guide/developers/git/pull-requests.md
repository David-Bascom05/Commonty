---
title: Issues and pull requests
section: Git
order: 233
description: Open an issue, open a pull request, read it and merge it, all from a terminal.
---

You can do all of this in the app, under **Git**. This page does it from a terminal. Every command prints JSON, so these examples use [jq](https://jqlang.org) to show the part that matters.

## Get a repository ready

```sh
git init -q -b main shed && cd shed
echo "hammer" > tools.txt
git add tools.txt && git commit -q -m "List the tools"
git remote add origin commonty://ann/shed
git push -q -u origin main
```

## Open an issue

```sh
commonty issue create shed --title "The saw is missing" --body "It hung by the door."
```

```text
{"number":1}
```

Issues and pull requests share one row of numbers.

## Open a pull request

Push a branch, then name it:

```sh
git switch -q -c add-saw
echo "saw" >> tools.txt
git commit -q -a -m "Add the saw"
git push -q -u origin add-saw
commonty pr create shed --title "Add the saw" --head add-saw --body "Found it."
```

```text
{"number":2}
```

It goes into `main`, unless you name another branch with `--base`. Push to the branch again and the pull request follows.

## Read it

```sh
commonty pr list shed | jq -r '.items[] | "\(.number)  \(.title)  by \(.author)"'
```

```text
2  Add the saw  by ann
```

```sh
commonty pr diff shed 2 | jq -r .diff
```

```text
diff --git a/tools.txt b/tools.txt
index 1a2b3c4..5d6e7f8 100644
--- a/tools.txt
+++ b/tools.txt
@@ -1 +1,2 @@
 hammer
+saw
```

## Comment on a line

```sh
commonty pr comment shed 2 --path tools.txt --line 2 --body "The small one or the large one?"
commonty pr view shed 2 | jq -r '.comments[] | "\(.author): \(.text)"'
```

```text
null
ann: The small one or the large one?
```

A comment prints `null`: it is done, and has nothing to add. The app shows it under its line in the pull request's **Files**, where you can also answer it.

## Review

You review other members' pull requests, not your own. Name the repository with its owner:

```sh
commonty pr review bo/tool 4 approve --body "Works here."
```

## Merge it

```sh
commonty pr merge shed 2 | jq -r 'keys[]'
```

```text
merged
```

The app asks first. Choose how with `--method merge`, `squash` or `rebase`. Then bring it home:

```sh
git switch -q main && git pull -q
cat tools.txt
```

```text
hammer
saw
```

## Close the issue

```sh
commonty issue edit shed 1 --state done
commonty issue list shed --state closed | jq -r '.items[].title'
```

```text
null
The saw is missing
```

## When a merge is refused

- `this branch has conflicts with its base`: merge the base into your branch, push, and merge again.
- `its branch moved since`: someone pushed to it. Read the new commits, then merge again.
- `the pull request below this one in its stack must merge first`: it is based on another pull request's branch. Merge that one first.
- `only the repository's owner merges, for now`: ask the owner.

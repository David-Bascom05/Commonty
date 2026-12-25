---
title: Choose what starts a workflow
section: Workflows
order: 252
description: Start a workflow on a push, a tag, a pull request or the merge queue, and only for some files.
---

`on:` says what starts a workflow. Three things do today: a push, a pull request, and the merge queue. Commonty reads GitHub's other events, `schedule` and `workflow_dispatch` among them, but nothing raises them yet, so a workflow with only those never starts.

These examples use a repository `garden`:

```sh
mkdir garden && cd garden
git init -q -b main
git remote add origin commonty://ann/garden
mkdir -p .commonty/workflows docs
```

## A push to some branches

```sh
cat > .commonty/workflows/main.yml <<'EOF'
on:
  push:
    branches: [main, 'release/**']
jobs:
  test:
    runs-on: nixos
    steps:
      - run: echo "Testing $GITHUB_REF_NAME"
EOF
git add . && git commit -q -m "Test main" && git push -q origin main
```

When it is done:

```sh
commonty git runs garden | grep yml
```

```text
4c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/main.yml  test
```

`*` matches within one part of a name, and `**` across `/`. Leave a branch out with `!`, as in `['**', '!draft/**']`: the last pattern that matches decides. `branches-ignore` is the opposite of `branches`, and one event can't have both.

## A tag

```sh
cat > .commonty/workflows/release.yml <<'EOF'
on:
  push:
    tags: ['v*']
jobs:
  release:
    runs-on: nixos
    steps:
      - run: echo "Releasing $GITHUB_REF_NAME"
EOF
git add . && git commit -q -m "Release tags" && git push -q origin main
git tag v1.0 && git push -q origin v1.0
```

When it is done:

```sh
commonty git runs garden | grep release.yml
```

```text
4c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/release.yml  release
```

The push to `main` did not start it, and the tag did not start `main.yml`: a workflow with only branch filters skips tags, and the other way round.

## Only when some files change

```sh
cat > .commonty/workflows/docs.yml <<'EOF'
on:
  push:
    branches: [main]
    paths: ['docs/**']
jobs:
  docs:
    runs-on: nixos
    steps:
      - run: ls docs
EOF
git add . && git commit -q -m "Check the docs" && git push -q origin main
echo "Water on Friday" > docs/water.md
git add . && git commit -q -m "When to water" && git push -q origin main
```

When it is done:

```sh
commonty git runs garden | grep -c docs.yml
```

```text
1
```

Two pushes, one run: the first changed nothing in `docs`. `paths-ignore` is the opposite. When a push changes more than 300 files, or makes a new branch, the workflow runs whatever its paths say.

## A pull request

```yaml
on: pull_request
jobs:
  test:
    runs-on: nixos
    steps:
      - run: echo "Pull request ${{ github.event.pull_request.number }}"
```

It runs when a pull request is opened, and again when its branch gets new commits. It runs the branch's own commit, not a merge of it. Other types, such as `labeled` or `closed`, are read but start nothing yet.

A pull request from a fork, or from someone who can't write to the repository, waits. It runs once someone who can write approves that revision, and it never gets a secret.

## The merge queue

```yaml
on:
  push:
    branches: [main]
  merge_group:
jobs:
  test:
    runs-on: nixos
    steps:
      - run: echo "Testing $GITHUB_SHA"
```

[Merge queue](../git/merge-queue.md) says when `merge_group` comes.

## When nothing starts

- The file isn't in `.commonty/workflows` with a name ending in `.yml` or `.yaml`. Files in `.github/workflows` don't run.
- The branch, tag or path filter leaves the push out.
- The file has a mistake. `commonty git runs` says which: see [When the file has a mistake](failures.md#when-the-file-has-a-mistake).
- It uses an action that can't be fetched, `actions/checkout` among them. [What is different](github-actions.md) says why you don't need that one.
- The app is closed or locked, so the job waits.

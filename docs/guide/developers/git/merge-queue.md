---
title: The merge queue
section: Git
order: 234
description: Test each change together with the ones ahead of it, and merge only what passed.
---

Two pull requests can each pass their tests and still break when both are merged. A merge queue tests every pull request on top of the ones ahead of it, and moves the branch only to a commit that passed.

You need a repository whose workflow has a job to test it. We call it `test`.

## Turn it on

```sh
git init -q -b main mill && cd mill
echo "wheel" > parts.txt
git add parts.txt && git commit -q -m "Start"
git push -q commonty://ann/mill main
commonty queue mill on --checks test --depth 2
```

```text
{"checks":["test"],"depth":2}
```

`--checks` names the checks each pull request must pass. `--depth` is how many it tests at once, from 1 to 16. The app asks before it changes the queue.

While the queue is on, nothing else lands on the branch.

## Let your workflow run for it

The queue makes a branch called `queue/<number>` for each candidate and starts its workflows with the `merge_group` event. Your workflow needs that event:

```yaml
on:
  pull_request:
  merge_group:
```

## Queue a pull request

```sh
commonty pr queue mill 7
```

The app asks first. Take it out again with `commonty pr unqueue mill 7`.

## What happens then

- It passes: the branch moves to that very commit.
- It fails: the pull request leaves the queue. The ones behind it are tested again without it.
- You push to it: it leaves the queue. Queue it again when you are ready.
- Its run was cancelled or found no machine: that is no result, and it waits.

The app moves the queue on when it syncs. To have it look now:

```sh
commonty queue mill
```

```text
{"steps":[]}
```

`steps` is empty when there is nothing to do.

## Turn it off

```sh
commonty queue mill off
```

```text
{"checks":[],"depth":null}
```

## Limits

- You watch the queue from a terminal: the app has no page for it. Its setting is in the app too, as the rule `merge queue` in the repository's **Settings**, under **Branch and tag rules**.
- A pull request from a fork can't be queued. Nor can one that changes the workflow a required check comes from, because its result can't be trusted. Merge those by hand, with the queue off.

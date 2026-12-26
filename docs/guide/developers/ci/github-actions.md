---
title: What is different from GitHub Actions
section: Workflows
order: 258
description: What works the same, what works partly and what doesn't, so you can move a workflow.
---

The format is the same. To move a workflow, copy its file from `.github/workflows` to `.commonty/workflows`, take out `actions/checkout`, and check this table for the rest.

## Where and when

| Feature | Works | What to know |
| --- | --- | --- |
| Files in `.github/workflows` | No | Only `.commonty/workflows` is read. |
| `push`, with branches, tags and paths | Yes | |
| `pull_request` | Partly | Opened, and new commits. It runs the branch's commit, not a merge. |
| `merge_group` | Yes | From Commonty's [merge queue](../git/merge-queue.md). |
| `workflow_dispatch` | Yes | With inputs, from the app or `commonty git run-workflow`: see [By hand](triggers.md#by-hand). |
| `schedule` | No | Read, but nothing starts it yet. |
| `release`, `issues`, `workflow_run` and every other event | No | The same. |
| Running a commit again | Yes | `commonty git rerun`: see [Run it again](failures.md#run-it-again). |

## Jobs

| Feature | Works | What to know |
| --- | --- | --- |
| `needs`, `if`, `outputs` | Yes | |
| `strategy`: matrix, `include`, `exclude`, `fail-fast`, `max-parallel` | Yes | At most 256 combinations. |
| `timeout-minutes`, `continue-on-error` | Yes | |
| `runs-on: ubuntu-latest` | Partly | A smaller Ubuntu, with the tools of `ubuntu-slim`. |
| `runs-on: windows-latest` | Partly | On your own box with its own Windows licence. |
| `runs-on: macos-latest` | No | |
| `concurrency` | Yes | On a workflow or a job, with `cancel-in-progress`. Only runs started from the same device wait for each other. |
| `container`, `services` | No | Steps run on the machine itself. |
| Reusable workflows (`uses:` on a job) | No | |
| `environment` | Yes | Make it in the repository's settings first, or the job fails: see [Environments](secrets.md#keep-a-secret-for-an-environment). |
| `permissions` | No | There is no token to limit. With `id-token: write` the job is never sent. |

## Steps

| Feature | Works | What to know |
| --- | --- | --- |
| `run`, `shell`, `env`, `if`, `id` | Yes | |
| Expressions and `hashFiles` | Yes | |
| `$GITHUB_OUTPUT`, `$GITHUB_ENV`, `$GITHUB_STEP_SUMMARY` | Yes | |
| `::error::`, `::warning::`, `::notice::` | Yes | The first 50 of a job. |
| `github.event` | Partly | Common values are there. The file `$GITHUB_EVENT_PATH` is not. |
| `github.run_id`, `github.server_url` | Partly | They are there, but are not Commonty's. |
| `vars` | No | Read as empty. |
| `secrets` | Partly | A repository's own, and an environment's. `GITHUB_TOKEN` is empty. |

## Actions

| Feature | Works | What to know |
| --- | --- | --- |
| `actions/checkout` | No | Take it out: your commit is there when the job starts. A workflow that has it doesn't start yet. |
| An action in your repository, `./path` | Yes | |
| An action from GitHub | Yes | Copied and pinned, see below. |
| An action in a Commonty repository | Yes | Yours, or another member's public one. |
| `docker://` | No | |
| An action that calls GitHub's API | No | There is no GitHub, and no token for it. |

## Actions are pinned

GitHub follows a tag such as `@v4` wherever it moves. Commonty doesn't. The first time a pushed workflow uses an action, Commonty:

1. looks for `owner/repo` on Commonty, and then on GitHub;
2. copies GitHub's into a **public** repository of yours, `github--owner--repo`;
3. pins it to the exact commit.

From then on every run uses that commit. See the pins, and what has moved since, with `commonty git actions` and `commonty git action-updates`. Take one update with `commonty git action-update`. [commonty git](../cli/git.md) describes each.

A pull request can use only actions that are pinned already.

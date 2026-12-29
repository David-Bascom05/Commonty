---
title: Workflows
description: How Commonty runs your repository's workflows, what a failed job does to the others, and CI secrets.
---

Commonty runs the workflow files in your repository, in GitHub's format.

## When something fails

A run is marked failed as soon as one of its jobs fails, or one step of a
job, even while other jobs are still going. You see "failed, 3 still
running" and the name of the job, and you are told then. A job marked
`continue-on-error` does not count.

You choose what happens to the other jobs:

- **Finish** them, to see every problem. This is the default.
- **Stop** them at the first failure, to free your machines. This is the
  default in the merge queue. Jobs marked `if: always()` still run.

For one repository, choose **When a job fails** in its settings in the app,
or:

    commonty git on-failure <repo> stop

For one workflow, add this line at the top of its file (GitHub ignores it):

    # commonty: on-failure=stop

A job stopped this way says "stopped, because <job> failed". Nothing is wrong
with it.

## Actions that ask GitHub

Some actions look things up at GitHub's API. In a private repository that can
tell GitHub the repository's name, so its jobs are not given the address. If
one needs it, turn on **Give jobs GitHub's API** in the repository's settings,
under Actions, or write this in the workflow, at its top or in one job:

    env:
      GITHUB_API_URL: https://api.github.com

## Secrets

Add them under **CI secrets** in the repository's settings, or with
`commonty git secret-set`. You can hold each to some branches or workflows.
Jobs get them only on your own boxes, never for someone else's pull request,
and nobody can read a value back.

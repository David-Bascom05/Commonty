---
title: Workflows
section: Workflows
order: 250
description: Run your tests and builds on your own boxes when you push, in GitHub Actions' format.
---

A workflow is a file in your repository that says what to run, and when. Commonty reads GitHub Actions' format and runs each job in a machine of its own, made for the job and thrown away after it.

## Start here

[Your first workflow](first-workflow.md): push a test, see it pass, break it, and read why.

## Do one thing

- [Choose what starts a workflow](triggers.md)
- [Jobs and machines](jobs-and-machines.md): order, matrix, conditions, images and sizes
- [Use a secret](secrets.md)
- [Cache what is slow to make](caches.md)
- [Keep files a job made](artifacts.md)
- [Read a failure, and choose what it stops](failures.md)

## Look something up

- [What is different from GitHub Actions](github-actions.md): a table of what works, what works partly and what doesn't
- [The commands](../cli/git.md): `git runs`, `run-output`, `checks` and the rest

## What you need

- A box of your own that runs CI, or a public repository. Public jobs may run on other members' boxes: [Jobs and machines](jobs-and-machines.md) says when.
- The Commonty app open and unlocked on the device you push from. It sends each job to its machine and brings the result back. With the app closed, jobs wait.

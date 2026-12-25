---
title: Cache what is slow to make
section: Workflows
order: 255
description: Keep downloads and builds between runs, with actions/cache or on the box itself.
---

A job starts from an empty machine. A cache brings back what an earlier run downloaded or built.

## With actions/cache

```yaml
on: push
jobs:
  test:
    runs-on: nixos
    steps:
      - uses: actions/cache@v4
        with:
          path: ~/.npm
          key: npm-${{ hashFiles('package-lock.json') }}
          restore-keys: npm-
      - run: npm ci
      - run: npm test
```

`key` names this cache exactly, and `restore-keys` are beginnings to fall back on. A saved cache never changes, so put what decides its content in the key, as `hashFiles` does here.

The first push that uses the action copies it into your account, as [What is different](github-actions.md) explains.

## Where it is kept

On your own box, each job has a cache disk that stays between runs. That gives these rules:

- Only a passing run of a push to the default branch keeps what it saved. Every other run reads the cache, and what it saves is thrown away with it.
- Runs of tags and of forks have no cache. What you release is built from its commit alone.
- Jobs on another member's box, and Windows jobs, have no cache.
- Each job has its own, and a new job starts from what the repository's other jobs saved.
- A box keeps 64 GB for all its caches. Past that the oldest go.

So a cache can be missing at any time. A job must work without one.

A [bucket](../s3/index.md) can't be a job's cache: a job can't reach your computer's S3 address.

## Nix needs nothing

On `nixos` and `commonty`, what Nix builds or downloads is on the same disk. The next run takes it from there, with no step for it.

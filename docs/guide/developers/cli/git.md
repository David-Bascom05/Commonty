---
title: commonty git
section: Command line
order: 220
description: Repositories, runs, releases, packages, caches, secrets and actions from a terminal.
---

Cloning, fetching and pushing are git's own commands. These do the rest: a repository's settings, its runs, releases, packages, caches, secrets and actions. They work on your own repositories, named `notes` or `ann/notes`.

This page is written from the command itself. [Examples](examples.md) shows these commands at work.

## git list

```text
commonty git list
```

Lists your repositories.

**Prints:** One repository a line: `owner/name`, `public` or `private`, its description, then its topics in brackets.

**Changes nothing.**

## git public

```text
commonty git public <repo>
```

Makes a repository public: anyone can read it.

**Prints:** The repository in one line: `owner/name`, `public` or `private`, its description, then its topics in brackets.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git private

```text
commonty git private <repo> [--lose-missing]
```

Makes a repository private again.

- `--lose-missing`: Go on even if no box gives back some of its Git LFS objects. Those are lost for good, so the app asks first.

**Prints:** The repository in one line: `owner/name`, `public` or `private`, its description, then its topics in brackets.

**Makes a change.** A program you allowed only to read is refused.

## git describe

```text
commonty git describe <repo> [--description <text>] [--topics a,b] [--default-branch <branch>]
```

Changes a repository's description, topics or default branch. What you leave out stays.

- `--description <text>`: Its description.
- `--topics a,b`: Its topics, separated by commas. They replace the ones it has.
- `--default-branch <branch>`: The branch a clone checks out.

**Prints:** The repository in one line: `owner/name`, `public` or `private`, its description, then its topics in brackets.

**Makes a change.** A program you allowed only to read is refused.

## git delete

```text
commonty git delete <repo>
```

Deletes a repository.

**Prints:** Nothing, or how many boxes have not answered yet. Each removes it when it does.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git runs

```text
commonty git runs <repo>
```

Lists a repository's workflow runs, newest first.

**Prints:** For each run its id, conclusion, workflow and job, then a line for each output with its size in bytes and name. Runs still going come last, with no id yet.

**Changes nothing.**

## git checks

```text
commonty git checks <repo> <commit>
```

Shows one commit's checks, and whether each check its branch requires passes. Name the commit by all 40 digits.

**Prints:** One check a line: conclusion, workflow, job, run, attempt and runner. Then `required check <name>: passes` or `does not pass`.

**Changes nothing.**

## git workflows

```text
commonty git workflows <repo> [--ref <branch or tag>]
```

Lists the workflows you can start by hand: those with `workflow_dispatch`.

- `--ref <branch or tag>`: Read them there. The default branch, unless you say.

**Prints:** JSON: a list, each with `workflow` (its file), `name` and `inputs`.

**Changes nothing.**

## git run-workflow

```text
commonty git run-workflow <repo> <workflow> [name=value ...] [--ref <branch or tag>]
```

Starts one of them. Name it by its file, such as `water.yml`. Give each input as `name=value`, at most 25.

- `--ref <branch or tag>`: Run it there. The default branch, unless you say.

**Prints:** JSON: `queued`, how many jobs were queued now, with the `workflow` and the `commit` it runs on.

**Makes a change.** A program you allowed only to read is refused.

## git rerun

```text
commonty git rerun <repo> <commit> [--all]
```

Runs a commit's workflows once more: what did not pass, and the jobs those need. Name the commit by all 40 digits. A branch, a tag or an open pull request must be at it, and no run of it still going.

- `--all`: Run every job again, also those that passed.

**Prints:** JSON: `queued`, how many jobs were queued now, and `pulls`, the pull requests whose jobs come with the next pass over them.

**Makes a change.** A program you allowed only to read is refused.

## git wait

```text
commonty git wait [--since <at>] [--seconds <1-600>]
```

Waits until something in Git or CI changes, instead of asking again and again. Without `--since` it answers at once.

- `--since <at>`: The `at` of the answer before: ends when something has changed since.
- `--seconds <1-600>`: How long to wait at most. 60, unless you say.

**Prints:** JSON: `at`, to wait on next, and `changed`. It says that something changed, not what.

**Changes nothing.**

## git run-output

```text
commonty git run-output <repo> <run> [<output>]
```

Prints one output of a run. Without a name, it is the log.

**Prints:** The output's bytes.

**Changes nothing.**

## git run-delete

```text
commonty git run-delete <repo> <run>
```

Deletes a run with its log and artifacts.

**Prints:** Nothing.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git releases

```text
commonty git releases <repo>
```

Lists a repository's releases, newest first.

**Prints:** For each release its tag, date (UTC), name, and `draft` or `prerelease`, then a line for each file with its size in bytes and name.

**Changes nothing.**

## git release

```text
commonty git release <repo> <tag> [--name <text>] [--notes <text>] [--draft] [--prerelease] [<file>...]
```

Publishes a release on a tag you have pushed, with its files. A release has at most 1,000 files, each at most 5 GB.

- `--name <text>`: Its name. The tag, unless you say.
- `--notes <text>`: Its notes.
- `--draft`: Mark it a draft.
- `--prerelease`: Mark it a prerelease.

**Prints:** Nothing.

**Makes a change.** A program you allowed only to read is refused.

## git release-download

```text
commonty git release-download <repo> <tag> <file> [<to> | -]
```

Saves one file of a release: under its own name, at `<to>`, or to standard output with `-`. A file already there is replaced.

**Prints:** Nothing, or the file's bytes with `-`.

**Changes nothing.**

## git release-delete

```text
commonty git release-delete <repo> <tag>
```

Deletes a release and its files. The tag stays.

**Prints:** Nothing.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git packages

```text
commonty git packages <repo>
```

Lists a repository's packages, every version, newest first.

**Prints:** For each version its kind, name, version and date (UTC), then a line for each file with its size in bytes and name.

**Changes nothing.**

## git package-publish

```text
commonty git package-publish <repo> <npm | pypi | cargo | oci> <file> [--name <image>] [--tag <tag>]
```

Publishes a package file: npm's tarball, a wheel or source archive, a `.crate`, or an OCI image layout's tar. Its name and version are read from the file. A file is at most 5 GB.

- `--name <image>`: An image's name.
- `--tag <tag>`: An image's tag.

**Prints:** The kind, name and version published.

**Makes a change.** A program you allowed only to read is refused.

## git package-download

```text
commonty git package-download <repo> <kind> <name> <version> <file> [<to> | -]
```

Saves one file of a package version: under its own name, at `<to>`, or to standard output with `-`. A file already there is replaced.

**Prints:** Nothing, or the file's bytes with `-`.

**Changes nothing.**

## git package-delete

```text
commonty git package-delete <repo> <kind> <name> <version>
```

Deletes one version of a package, with its files.

**Prints:** Nothing.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git caches

```text
commonty git caches <repo>
```

Lists the caches its workflows saved, newest first.

**Prints:** One cache a line: size in bytes, date (UTC), scope and key.

**Changes nothing.**

## git cache-delete

```text
commonty git cache-delete <repo> [<key>]
```

Deletes the caches of one key. Without a key, it deletes every cache.

**Prints:** One line when it is done.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git secrets

```text
commonty git secrets <repo>
```

Lists the names of its workflow secrets. Nothing reads a value back.

**Prints:** One secret a line, with its name.

**Changes nothing.**

## git secret-set

```text
commonty git secret-set <repo> <NAME> [--branches <a,b>] [--workflows <x.yml,y.yml>]
```

Sets a secret for its workflows. The value is read from standard input, so it is not in your shell's history. One line end at the end is dropped. A repository holds at most 100 secrets.

- `--branches <a,b>`: Only runs of these branches get it.
- `--workflows <x.yml,y.yml>`: Only these workflow files get it.

**Prints:** Nothing.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git secret-delete

```text
commonty git secret-delete <repo> <NAME>
```

Deletes a secret.

**Prints:** Nothing.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git on-failure

```text
commonty git on-failure <repo> [finish|stop|default]
```

Shows, or sets, what a failed job does to a run's other jobs: `finish` lets them go on, `stop` stops them, `default` goes back to Commonty's choice.

**Prints:** The choice now: `finish`, `stop` or `default`.

**Makes a change.** A program you allowed only to read is refused.

## git actions

```text
commonty git actions <repo>
```

Lists the actions its workflows use, each pinned to a commit.

**Prints:** One action a line: its `uses:`, the commit, the repository its code comes from, and where in it.

**Changes nothing.**

## git action-updates

```text
commonty git action-updates <repo>
```

Lists the pinned actions whose tag or branch names another commit now.

**Prints:** One action a line: its `uses:`, then the pinned commit `->` the new one.

**Changes nothing.**

## git action-update

```text
commonty git action-update <repo> <owner/repo@ref> <commit>
```

Moves an action's pin to a commit `action-updates` named.

**Prints:** The pin as it is now, as `actions` prints it.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## git action-add

```text
commonty git action-add <repo> <owner/repo@ref>
```

Pins an action before a workflow uses it. One from GitHub is first copied into a public repository of yours.

**Prints:** The pin, as `actions` prints it.

**Asks first.** The app asks you every time, unless you chose "Allow everything" for this program.

## Exit codes

- `0`: done.
- `1`: not done. Standard error says why, after `commonty:`.
- `3`: this service is off for programs, or its app is off. The message names the setting.

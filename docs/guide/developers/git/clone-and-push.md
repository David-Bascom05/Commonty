---
title: Clone, pull and push
section: Git
order: 231
description: Commonty addresses, what each refusal means, and making a repository public.
---

## Addresses

- `commonty://<you>/<name>`: your own repositories, private or public, through the app.
- `https://git.commonty.org/<member>/<name>.git`: anyone's public repository. It needs no app and no account, and it is read only.

A name is 1 to 100 of `a-z`, `0-9`, `.`, `_` and `-`.

## Clone and push

```sh
git init -q -b main orchard && cd orchard
echo "Apple" > trees.txt
git add trees.txt && git commit -q -m "First tree"
git remote add origin commonty://ann/orchard
git push -u origin main
```

```text
To commonty://ann/orchard
 * [new branch]      main -> main
branch 'main' set up to track 'origin/main'.
```

```sh
cd .. && git clone -q commonty://ann/orchard orchard-2 && cd orchard-2
echo "Pear" >> trees.txt
git commit -q -a -m "Second tree"
git push
```

```text
To commonty://ann/orchard
…
```

A name that isn't one of your repositories is refused, and nothing is made:

```sh
git clone commonty://ann/orchid; echo "exit code $?"
```

```text
Cloning into 'orchid'...
commonty: orchid: no such repository. `commonty git list` shows yours
exit code 128
```

A push is different: pushing to a new name makes that repository.

## When a push is refused

Someone, or another device of yours, pushed first:

```sh
cd ../orchard
echo "Plum" > stone-fruit.txt
git add stone-fruit.txt && git commit -q -m "Third tree"
git push; echo "exit code $?"
```

```text
To commonty://ann/orchard
 ! [remote rejected] main -> main (non-fast-forward)
…
exit code 1
```

Take their commits in, then push again:

```sh
git pull -q --rebase
git push
```

```text
To commonty://ann/orchard
…
```

Other refusals:

- `the most a file may be is 100 MB`: keep it with [Git LFS](large-files.md).
- `Commonty keeps branches and tags only`: push only refs under `refs/heads/` and `refs/tags/`.
- `… is not yours`: clone a public repository of another member from its `https://` address. The message gives it.

## Force-push

The app asks each time, and tells you how many commits the push replaces:

```sh
git commit -q --amend -m "Third tree, a plum"
git push --force
```

```text
To commonty://ann/orchard
 + 1a2b3c4...5d6e7f8 main -> main (forced update)
```

Use `--force`. `--force-with-lease` is refused for now. `--force` replaces whatever is on the branch, so run `git fetch` first and look at what you would replace.

Deleting a branch or tag with a push asks too.

## Make it public, or private again

```sh
commonty git public orchard
```

```text
ann/orchard  public  
```

The app asks first. A public repository is not encrypted: anyone can read it, with its whole history.

```sh
commonty git private orchard
```

```text
ann/orchard  private  
```

Your boxes then remove the public copy. A box that is off removes it when it is back. Copies other people made stay with them, so change any password or key that was in it.

## Delete it

```sh
commonty git delete orchard
```

The app asks first. The repository leaves your list. Your clones stay as they are.

---
title: Copy files and code
section: Computers
order: 243
description: Copy a file or a folder to a computer and back, and use a repository on it with git.
---

Everything here goes through your own login, with programs the computer already has. `scp`, `sftp` and `rsync` don't go through `commonty computer ssh` by themselves, so these use `cat`, `tar` and `git`.

The examples use a computer named `workshop`. The first login also prints a line about known hosts, once.

## One file there

```sh
echo "Beans, two rows" > plan.txt
commonty computer ssh workshop 'cat > plan.txt' < plan.txt
```

## One file back

```sh
commonty computer ssh workshop cat plan.txt > plan-back.txt
cat plan-back.txt
```

```text
Beans, two rows
```

## A folder there

```sh
mkdir -p seeds && echo 12 > seeds/beans && echo 30 > seeds/peas
tar -cz seeds | commonty computer ssh workshop tar -xz
commonty computer ssh workshop ls seeds
```

```text
beans
peas
```

A file with the same name on the computer is replaced. Files that are only there stay.

## A folder back

```sh
mkdir -p from-workshop
commonty computer ssh workshop tar -cz seeds | tar -xz -C from-workshop
ls from-workshop/seeds
```

```text
beans
peas
```

## Work on a repository there

A computer has git but not the Commonty app, so it can't open `commonty://` addresses. Push to it from your device instead.

Make an empty repository on the computer, once:

```sh
commonty computer ssh workshop git init -q -b main garden
commonty computer ssh workshop git -C garden config receive.denyCurrentBranch updateInstead
```

The second line lets a push update the files there too, as long as nobody changed them on the computer.

Then tell git to reach it with your login, and push:

```sh
export GIT_SSH_COMMAND="commonty computer ssh" GIT_SSH_VARIANT=simple
git init -q -b main garden && cd garden
echo "# Garden" > README.md
git add README.md && git commit -q -m "Start the garden notes"
git remote add workshop workshop:garden
git push -q workshop main
commonty computer ssh workshop cat garden/README.md
```

```text
# Garden
```

To bring back what you committed on the computer:

```sh
git pull -q workshop main
```

`GIT_SSH_COMMAND` changes every ssh address in that terminal, so use a terminal just for this, or keep it to one repository:

```sh
unset GIT_SSH_COMMAND GIT_SSH_VARIANT
git config core.sshCommand "commonty computer ssh"
git config ssh.variant simple
git fetch workshop
```

## Where to keep things

Only `/home` stays when you [reset the system](system.md). And a computer's disk is on one box, so push finished work to [Commonty](../git/clone-and-push.md) from your device.

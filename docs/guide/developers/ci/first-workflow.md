---
title: Your first workflow
section: Workflows
order: 251
description: Push a test that runs on your box, see it pass, break it, and read why.
---

In this tutorial you write a small test, let Commonty run it on every push, and find out what happens when it fails.

You need a terminal that can use Commonty with **Git** turned on, as in [Set up a terminal](../start/set-up.md), and what [Workflows](index.md) lists under "What you need". `ann` stands for your username. The last steps use [jq](https://jqlang.org).

## 1. Make a repository with a test

```sh
mkdir garden && cd garden
git init -q -b main
echo "beans 12" > stock.txt
cat > test.sh <<'EOF'
count=$(awk '/beans/ { print $2 }' stock.txt)
echo "There are $count beans"
test "$count" -gt 0
EOF
bash test.sh
```

```text
There are 12 beans
```

## 2. Add a workflow

Workflows live in `.commonty/workflows`:

```sh
mkdir -p .commonty/workflows
cat > .commonty/workflows/test.yml <<'EOF'
name: Test
on: push
jobs:
  stock:
    runs-on: nixos
    steps:
      - name: Count the beans
        run: bash test.sh
EOF
```

On every push, this starts a NixOS machine, puts your commit in it, and runs `test.sh`. There is no checkout step: your files are already there.

## 3. Push it

```sh
git add . && git commit -q -m "Count the beans"
git push -q commonty://ann/garden main
```

## 4. See it pass

A machine takes a little while to start. Until the job is done, `commonty git runs garden` prints one line with `running` and the workflow, and no id. Then:

```sh
commonty git runs garden
```

```text
4c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/test.yml  stock
             162  log
           10240  artifacts.tar
```

You see the run's id, how it ended, the workflow and the job, then what it left. The app shows the same under **Git**, in the repository's **Actions**.

## 5. Break it

```sh
echo "beans 0" > stock.txt
git commit -q -a -m "Eat the beans"
git push -q commonty://ann/garden main
```

When it is done:

```sh
commonty git runs garden | grep test.yml
```

```text
8e2b7c1d5f0a49368e2b7c1d5f0a4936  failure  .commonty/workflows/test.yml  stock
4c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/test.yml  stock
```

The newest is first.

## 6. Read why

A log is one JSON event a line. This prints what each step said:

```sh
run=$(commonty git runs garden | awk 'NR == 1 { print $1 }')
commonty git run-output garden $run | jq -rR 'fromjson? | select(.type == "step_finished") | .output'
```

```text
Exit code: 1
Command: bash test.sh

Standard Output:
There are 0 beans
```

The test counted no beans, so its last line failed and the step ended with 1.

## Next

- [Choose what starts a workflow](triggers.md)
- [Jobs and machines](jobs-and-machines.md)
- Coming from GitHub? [What is different](github-actions.md)

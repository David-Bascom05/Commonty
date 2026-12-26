---
title: Keep files a job made
section: Workflows
order: 256
description: Upload a build, pass it to the next job, and get it on your own computer.
---

An artifact is a file, or a folder, that a job made and you want after its machine is gone.

## Upload one, and use it in a later job

```yaml
on: push
jobs:
  build:
    runs-on: nixos
    steps:
      - run: mkdir -p out && date > out/built.txt
      - uses: actions/upload-artifact@v4
        with:
          name: site
          path: out
  check:
    needs: build
    runs-on: nixos
    steps:
      - uses: actions/download-artifact@v4
        with:
          name: site
          path: site
      - run: test -s site/built.txt
```

The later job must `need` the one that uploaded, and it runs on your own box. Use letters, digits, spaces and `._-` in an artifact's name: one with other characters may not reach the next job.

## Get it on your computer

Every run keeps what it uploaded in one archive, `artifacts.tar`. Here is a run to try it on:

```sh
mkdir garden && cd garden && git init -q -b main
mkdir -p .commonty/workflows
cat > .commonty/workflows/build.yml <<'EOF'
on: push
jobs:
  build:
    runs-on: nixos
    steps:
      - run: echo "Built $GITHUB_REF_NAME"
EOF
git add . && git commit -q -m "Build" && git push -q commonty://ann/garden main
```

When it is done, fetch the archive and list what is in it:

```sh
run=$(commonty git runs garden | awk 'NR == 1 { print $1 }')
commonty git run-output garden $run artifacts.tar > artifacts.tar
tar -tf artifacts.tar | grep report
```

```text
./.commonty-report/
./.commonty-report/report.json
```

This job uploaded nothing, so there is only Commonty's own report, with the job's outputs and summary. An artifact named `site` would be a folder `site` beside it. `tar -xf artifacts.tar` unpacks them all.

## How long they stay

Until you delete the run. Nothing expires, and it all counts as your storage:

```sh
commonty git run-delete garden $run
commonty git runs garden
```

A private repository's artifacts are encrypted. A public one's are public.

For a file others should find, such as a finished build, make a [release](../git/releases.md).

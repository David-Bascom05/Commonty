---
title: Jobs and machines
section: Workflows
order: 253
description: Order jobs, run one job many ways, pass values on, and choose the machine and its size.
---

These examples use a repository `garden`:

```sh
mkdir garden && cd garden
git init -q -b main
git remote add origin commonty://ann/garden
mkdir -p .commonty/workflows
```

## Order, a matrix and values

Jobs run side by side unless one `needs` another. This one decides which crops to test, tests each in a job of its own, and then reports:

```sh
cat > .commonty/workflows/crops.yml <<'EOF'
on: push
jobs:
  plan:
    runs-on: nixos
    outputs:
      crops: ${{ steps.list.outputs.crops }}
    steps:
      - id: list
        run: echo 'crops=["beans", "peas"]' >> "$GITHUB_OUTPUT"
  test:
    needs: plan
    name: test ${{ matrix.crop }}
    runs-on: nixos
    strategy:
      matrix:
        crop: ${{ fromJSON(needs.plan.outputs.crops) }}
    steps:
      - run: echo "Testing ${{ matrix.crop }}"
  report:
    needs: [plan, test]
    if: always()
    runs-on: nixos
    steps:
      - run: echo "Tests ended with ${{ needs.test.result }}" >> "$GITHUB_STEP_SUMMARY"
EOF
git add . && git commit -q -m "Test every crop" && git push -q origin main
```

When it is done:

```sh
commonty git runs garden | grep yml
```

```text
1c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/crops.yml  report
2c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/crops.yml  test peas
3c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/crops.yml  test beans
4c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/crops.yml  plan
```

What a job writes to `$GITHUB_STEP_SUMMARY` is a page of the run:

```sh
run=$(commonty git runs garden | awk 'NR == 1 { print $1 }')
commonty git run-output garden $run summary.md
```

```text
Tests ended with success
```

- A matrix may have at most 256 combinations, and a workflow 256 jobs.
- `fail-fast` is on unless you say `false`: one failed combination cancels the job's others.
- `max-parallel` limits how many run at once.

## Choose the machine

`runs-on` names an image:

| `runs-on` | What you get |
| --- | --- |
| `nixos` | NixOS with git, bash, Python, Node and Nix. `self-hosted` and `linux` mean this too. |
| `ubuntu-slim` | Ubuntu 24.04 with the tools of GitHub's `ubuntu-slim`. |
| `ubuntu-latest`, `ubuntu-24.04` | The same as `ubuntu-slim`, until a box has GitHub's full image. |
| `commonty` | NixOS with Rust, Node, Python and the libraries of Commonty's own app. |
| `android-emulator` | Linux with the Android SDK and an emulator. |
| `windows-latest`, `windows-2025` | Windows 11 with C++ build tools, Rust, Node and Python. Only on your own box, and only with a Windows licence of its own. |

macOS has no image. A box makes its images itself, so a new box may not have them all, and a job waits until a box has the one it names.

On `nixos`, get any other tool with Nix, which the image has:

```yaml
on: push
jobs:
  build:
    runs-on: nixos
    steps:
      - run: nix shell nixpkgs#go --command go build ./...
```

## Choose its size

On your own box a job gets 4 cores, 16 GB of memory and 32 GB of disk, or what the box allows if that is less. Ask for more or less with labels beside the image:

```yaml
on: push
jobs:
  build:
    runs-on: [nixos, cpu-8, memory-32gb]
    steps:
      - run: nproc
```

On another member's box a job gets 2 cores, 7 GB of memory and 16 GB of disk, unless its labels ask for something else.

A job that runs virtual machines of its own needs KVM. Only your own box gives it, and only to a job whose text has the word `kvm` in it.

## Time

A job may run 6 hours on your own box, and 30 minutes on another member's. `timeout-minutes` on the job changes that, up to 24 hours on your own and 6 on another's.

## Where a job runs

- A private repository's jobs run only on your own boxes, without a limit.
- A public repository's Linux jobs may run on any member's box, up to 1,000 minutes a month. After that they run on your own.
- A public job that reads a secret, names an environment, needs KVM or takes files from an earlier job runs on your own box.

A job can reach the internet over IPv4. It can't reach the box it runs on or that box's home network, and nothing can connect to it.

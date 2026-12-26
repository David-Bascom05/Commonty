---
title: When a job fails
section: Workflows
order: 257
description: Find the failed step, choose what a failure does to the other jobs, and see what a commit passed.
---

A run has failed as soon as one step fails its job, even while other jobs still run. The app tells you then. `commonty git runs` says `failed, 3 still running` with the failed job's name, and the repository's **Actions** page shows the same.

These examples use a repository `garden` whose `lint` job fails:

```sh
mkdir garden && cd garden && git init -q -b main
git remote add origin commonty://ann/garden
mkdir -p .commonty/workflows
cat > .commonty/workflows/check.yml <<'EOF'
on: push
jobs:
  lint:
    runs-on: nixos
    steps:
      - name: Look for tabs
        run: |
          echo "::error file=beds.txt,line=2::A tab, use spaces"
          exit 1
  test:
    needs: lint
    runs-on: nixos
    steps:
      - run: echo "Testing"
  tidy:
    needs: lint
    if: always()
    runs-on: nixos
    steps:
      - run: echo "Tidying up"
EOF
git add . && git commit -q -m "Check" && git push -q origin main
```

When it is done:

```sh
commonty git runs garden | grep yml
```

```text
1c1f0a9e7b3f48265d1c0a9e7b3f4826  success  .commonty/workflows/check.yml  tidy
2c1f0a9e7b3f48265d1c0a9e7b3f4826  failure  .commonty/workflows/check.yml  lint
```

`test` needed `lint`, so it was skipped. `tidy` ran because of `if: always()`.

## Find the reason

```sh
run=$(commonty git runs garden | grep failure | cut -d ' ' -f 1)
commonty git run-output garden $run summary.md
```

```text
## Annotations

- **Error** (beds.txt:2): A tab, use spaces

```

A line a step prints as `::error::`, `::warning::` or `::notice::` is an annotation, as on GitHub. The first 50 are here.

For all a step printed:

```sh
commonty git run-output garden $run | jq -rR 'fromjson? | select(.type == "step_finished" and .conclusion == "failure") | .name, .output'
```

```text
Look for tabs
Exit code: 1
Command: echo "::error file=beds.txt,line=2::A tab, use spaces"
exit 1


Standard Output:
::error file=beds.txt,line=2::A tab, use spaces
```

## Choose what happens to the other jobs

- **Finish** them, to see every problem. This is what happens unless you choose.
- **Stop** them at the first failure, to free your machines. This is what the merge queue does unless you choose. Jobs with `if: always()` still run.

For the whole repository:

```sh
commonty git on-failure garden stop
```

Give `finish`, `stop` or `default`. In the app it is **When a job fails**, in the repository's **Settings**, under **Actions**, which also shows the choice you made.

For one workflow, put this line at the top of its file. It counts before the repository's choice, and GitHub ignores it:

```yaml
# commonty: on-failure=stop
```

A job stopped this way says `stopped`, and its log names the job that failed. Nothing is wrong with it.

A job with `continue-on-error: true` doesn't fail the run.

## When the file has a mistake

A workflow that doesn't read never starts. The push goes through all the same, and `commonty git runs` doesn't list the workflow. If one you pushed is missing there, look in its file for:

- YAML that doesn't read, such as a list that never ends or a wrong indent.
- An event GitHub doesn't have, or a type that event doesn't have.
- A filter beside its opposite, such as `branches` with `branches-ignore`.
- A `needs` that names no job in the file.

[When nothing starts](triggers.md#when-nothing-starts) has the other reasons.

## Run it again

When the run has ended and the code is not to blame, run the same commit once more. Name it by all 40 digits:

```sh
commonty git rerun garden $(git rev-parse HEAD)
```

```text
{"pulls":[],"queued":1}
```

`queued` is how many jobs can start now. The jobs that need them follow. Jobs that passed don't run again, unless another needs them. Add `--all` to run every job. The new run's checks replace the old ones.

The commit must be at a branch, a tag or an open pull request. For a pull request, the jobs come with the app's next look at it, and `pulls` names it.

## Wait for the end in a script

`commonty git wait` ends when something in Git or in a run changes, so a script needn't ask every second. The first call answers at once, with `at`, the place to wait from:

```sh
at=$(commonty git wait | jq .at)
commonty git wait --since $at --seconds 2 | jq .changed
```

```text
false
```

Here nothing changed in 2 seconds. It says that something changed, not what: look at `commonty git runs` before you wait again, on the new answer's `at`.

## See what a commit passed

```sh
commonty git checks garden $(git rev-parse HEAD)
```

This lists the checks your boxes signed for that commit. The [merge queue](../git/merge-queue.md) reads these.

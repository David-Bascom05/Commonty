---
title: Use a secret
section: Workflows
order: 254
description: Give a job a token without writing it in the repository, and choose who gets it.
---

A secret is a value your jobs can read and your repository doesn't show, such as a token.

These examples use a repository `garden`:

```sh
mkdir garden && cd garden
git init -q -b main && git commit -q --allow-empty -m "Start"
git remote add origin commonty://ann/garden
git push -q origin main
```

## Set it

The value comes from standard input, so it isn't in your shell's history. The app asks you first:

```sh
printf 'not-a-real-token' > token.txt
commonty git secret-set garden SEED_TOKEN < token.txt
rm token.txt
commonty git secrets garden
```

```text
/SEED_TOKEN  private  
```

The name comes after the `/`. You can list names, never values. In the app it is **CI secrets**, in the repository's settings.

Names are capital letters, digits and `_`. They can't start with a digit, `GITHUB_` or `ACTIONS_`. A value is at most 48 KB.

## Read it in a job

```sh
mkdir -p .commonty/workflows
cat > .commonty/workflows/order.yml <<'EOF'
on: push
jobs:
  order:
    runs-on: nixos
    steps:
      - env:
          TOKEN: ${{ secrets.SEED_TOKEN }}
        run: echo "Ordering with $TOKEN"
EOF
git add . && git commit -q -m "Order seeds" && git push -q origin main
```

When it is done:

```sh
run=$(commonty git runs garden | awk 'NR == 1 { print $1 }')
commonty git run-output garden $run | jq -rR 'fromjson? | select(.type == "step_finished") | .output' | grep '^Ordering'
```

```text
Ordering with ***
```

The log hides it. Give a secret to the one step that needs it, through `env`, and never write it inside `run:` itself.

## Hold it to some branches or workflows

```sh
printf 'not-a-real-token' | commonty git secret-set garden SEED_TOKEN --branches main --workflows order.yml
git checkout -q -b try && git commit -q --allow-empty -m "Try" && git push -q origin try
```

When it is done:

```sh
run=$(commonty git runs garden | awk 'NR == 1 { print $1 }')
commonty git run-output garden $run | jq -rR 'fromjson? | select(.type == "step_finished") | .output' | grep '^Ordering'
```

```text
Ordering with 
```

A run that may not have a secret reads it as empty. It doesn't fail by itself. One held to branches is never given to a tag or a pull request.

## Who can get at it

- A job that reads a secret runs only on your own boxes.
- A pull request from a fork, or from someone who can't write to the repository, gets none.
- Anyone who can push a workflow to a branch the secret is for can read it. Hold it to a branch only people you trust can push to.
- Logs hide a value of 4 characters or more. Artifacts that hold one are not kept. A job that changes the value first, say to base64, gets past both.

## Not there yet

- `GITHUB_TOKEN` is empty.
- Secrets of an environment, and short-lived tokens for a cloud (`id-token: write`). A job that names an `environment`, or asks for such a token, is not sent to a box.

## Take it away

```sh
commonty git secret-delete garden SEED_TOKEN
commonty git secrets garden
```

This doesn't undo what a job already did with it. If a secret got out, replace it where it came from.

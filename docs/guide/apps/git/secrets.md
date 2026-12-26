---
title: Give workflows a secret
description: Keep a password or token for your jobs, out of your code.
---

A secret is a value a workflow can use without it being written in the repository. It goes only to jobs on your own boxes, and never to a pull request from someone else.

## Save a secret

1. Open your repository, then **Settings**, then **Actions**. Go to **CI secrets**.
2. Type its **Name**, in capitals, digits and underscores, such as `DEPLOY_TOKEN`.
3. Paste its **Value**.
4. To narrow who gets it, fill in **Only on these branches** or **Only for these workflows**. Put commas between several.
5. Click **Save secret**.

The value cannot be read back, so keep it somewhere else too. To change one, save it again under the same name.

## Delete a secret

1. Click **Delete** beside it. The button asks again, with the name.
2. Click it once more.

## Choose who may deploy

An environment is a place a job deploys to, such as `production`, with secrets of its own. A job that names it runs only from the branches you allow, and never for a pull request.

1. In the same place, go to **Environments** and type an **Environment name**.
2. Fill in **Branches that may deploy**, or leave it empty for the default branch alone.
3. Tick **Each run waits for your approval** if you want to [approve each one](runs.md#approve-a-run).
4. Click **Save environment**. You can then add secrets to it.

## If something goes wrong

- The name is refused: it may not start with a digit, `GITHUB_` or `ACTIONS_`.
- A job that names an environment fails, and its log says there is none: make it here first.
- A job does not get the secret: check the two limits. One kept for some branches is not given to runs for tags or pull requests.
- **Settings** is not there: the repository is another member's, or you are on a phone.

## Related

- [See what your workflows did](runs.md)

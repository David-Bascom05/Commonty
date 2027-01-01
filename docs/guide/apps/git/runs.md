---
title: See what your workflows did
description: Read the results, logs and files of your repository's automatic jobs.
---

A workflow is a file in `.commonty/workflows` that says what to run, such as your tests, and when: on a push, for one. Each job it runs shows as one run.

## See the runs

1. Open the repository, then **Actions**. **Runs** has the newest at the top.
2. Read the badge: **Passed**, **Failed**, **Running**, **Cancelled**, **Skipped** or **Timed out**.
3. Click the short code to see the commit it ran on.

## Start one by hand

This works in your own repository, in the app on a computer, for a workflow whose file has `workflow_dispatch` under `on`.

1. Open **Actions** and go to **Run a workflow**.
2. Type a **Branch or tag**, or leave it empty for the default branch.
3. Choose the **Workflow** and fill in what it asks for.
4. Click **Run**.

## Approve a run

A job for an [environment](secrets.md#choose-who-may-deploy) can wait for you. It shows as **Waiting** above the runs. Check its branch and commit, then click the button beside it to let it run.

## Read the log

In your own repository, every file a run made is a button with its name and size.

1. Click `log`. It is saved to your Downloads folder, and the app says where.
2. Click **Summary**, if the run has one, to read it on the page.

## Tidy up

- The bin beside a run deletes it, with its log and files.
- **Caches** lists what jobs kept to be faster next time. The bin beside one deletes it. The bin beside the heading deletes them all. The next run makes them again.

## If something goes wrong

- **No runs yet**: there is no workflow in the repository, or nothing has started it yet. Your jobs are sent and their results fetched by the app, so leave it open and unlocked.
- A job never starts: a private repository's jobs, and any that use a secret, run only on boxes of your own.
- **No workflow there can be run by hand**: no workflow on that branch or tag has `workflow_dispatch`.
- A run says **Failed**: read its log.

## Related

- [What a failed run means](../../developers/ci/failures.md)
- [Give workflows a secret](secrets.md)
- [Pin and update actions](actions.md)

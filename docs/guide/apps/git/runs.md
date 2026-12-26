---
title: See what your workflows did
description: Read the results, logs and files of your repository's automatic jobs.
---

A workflow is a file in `.commonty/workflows` that says what to run when you push, such as your tests. Each job it runs shows as one run.

## See the runs

1. Open the repository, then **Actions**. **Runs** has the newest at the top.
2. Read the badge: **Passed**, **Failed**, **Running**, **Cancelled**, **Skipped** or **Timed out**.
3. Click the short code to see the commit it ran on.

## Read the log

In your own repository, every file a run made is a button with its name and size.

1. Click `log`. It is saved to your Downloads folder, and the app says where.
2. Click **Summary**, if the run has one, to read it on the page.

## Tidy up

- The bin beside a run deletes it, with its log and files.
- **Caches** lists what jobs kept to be faster next time. The bin beside one deletes it. The bin beside the heading deletes them all. The next run makes them again.

## If something goes wrong

- **No runs yet**: there is no workflow in the repository, or you have not pushed since you added one. Your jobs are sent and their results fetched by the app, so leave it open and unlocked.
- A job never starts: a private repository's jobs, and any that use a secret, run only on boxes of your own.
- A run says **Failed**: read its log.

## Related

- [What a failed run means](../../developers/ci/failures.md)
- [Give workflows a secret](secrets.md)
- [Pin and update actions](actions.md)

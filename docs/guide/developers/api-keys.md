---
title: Give a program an API key
description: One key for the buckets and repositories a program needs, and nothing else.
---

A key lets a backup tool, a build server or a script on this computer use the buckets and repositories you choose. All your keys are in **Settings**, **API keys**, with what each one reaches, what it may do, when it was last used and when it ends.

## Make a key

![The New key form, with a bucket switched on](new-key.png)

1. Open **Settings**, then **API keys**, and click **New key**.
2. Type a **Name**, such as `Build server`, and choose the day it **Ends**. It starts at 30 days from now; a year is the longest.
3. Switch on the buckets it may use, and choose **Read**, **Read and add**, **Read, add and replace** or **Everything, delete too**. **Only names starting with** keeps it to one part of them.
4. Switch on the repositories it may use, and what it may do there. Without **Write** it only reads.
5. Click **Make key**.

A key can be for buckets, for repositories or for both. What you choose under one never counts for the other.

**New key** beside a bucket or in a repository's settings opens the same form, with that bucket or repository switched on.

## Connect the program

The secret is shown once, with what each program asks for:

- **Buckets (S3)**: **Address**, **Access key** and **Secret**.
- **Repositories (git)**: **Address**, **User name** and **Password**, and a line that sets up the `commonty` command.

The program must run on this computer, with Commonty open and unlocked.

## Replace or stop a key

- **Replace** makes a new secret for the same things and shows it. The old one stops at once.
- **Stop** ends the key. Programs using it stop working at once.

Removing a bucket takes it out of every key. A key that was only for that bucket stops; one that also reaches something else goes on with the rest. A bucket or repository you make later under the same name is not in any old key.

## Related

- [Give a program storage with a bucket](../apps/files/buckets.md)
- [Answer a key that asks](../apps/files/bucket-keys.md)
- [Push your code](../apps/git/first-push.md)

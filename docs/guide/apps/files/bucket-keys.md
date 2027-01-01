---
title: Answer, replace and stop a bucket's keys
description: What to do when a key asks, ends or is no longer needed.
---

Each key has a line under the buckets it reaches in **Files**, **Buckets**, and in **Settings**, **API keys**: its name, what it may do, when it was last used and when it ends.

## Answer a key that asks

A key set to ask waits for you before it replaces or deletes something.

1. Open **Files** and click **Buckets**. The question is at the top.
2. Read what the key wants to do, and which key it is.
3. Click **Allow** or **Don't allow**.

A yes holds for that step for ten minutes. After a day without an answer it counts as no. Locking Commonty drops the questions.

## Replace a key

Do this when a key is about to end, or you lost its secret.

1. On the key's line, click **Replace**. The old key stops at once.
2. Copy the new **Access key** and **Secret** into the program.

The new key may do the same as the old one, for as long again.

## Stop a key

1. On the key's line, click **Stop**.
2. Click **Stop** again, or **Keep** to leave it.

Programs using the key stop working at once.

## Remove a bucket

1. On the bucket's line, click **Remove**. The question names the keys it touches.
2. Click **Remove** again.

A key that was only for this bucket stops. One that also reaches something else goes on with the rest. The bucket is no longer public. Its files are kept.

## Related

- [Give a program storage with a bucket](buckets.md)
- [Give a program an API key](../../developers/api-keys.md)

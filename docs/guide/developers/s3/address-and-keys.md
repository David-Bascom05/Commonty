---
title: Address and keys
section: Buckets
order: 262
description: Where buckets answer, what each kind of key may do, and how to replace or stop one.
---

## The address

```text
http://127.0.0.1:41731
```

- Only programs on this computer can reach it.
- It answers while the app is running and unlocked, once you have made a bucket. Locking the app stops it.
- Buckets go in the path, `/garden/plan.txt`. Most programs call this path style. An address such as `garden.127.0.0.1` doesn't work.
- Any region is accepted. Use `us-east-1` if a program needs one.
- Every request must be signed, with S3's signature version 4.

Web pages can't use it: it doesn't answer a browser's cross-origin requests.

## What a key may do

You make a key for one bucket, in the app under **Files**, **Buckets**:

| Choice | List and read | Add new files | Replace files | Delete files |
| --- | --- | --- | --- | --- |
| **Read** | Yes | No | No | No |
| **Read and add** | Yes | Yes | No | No |
| **Read, add and replace** | Yes | Yes | Yes | No |
| **Everything, delete too** | Yes | Yes | Yes | Yes |

**Only names starting with (empty: all)** holds a key to part of the bucket, such as `photos/`. Such a key can't list the bucket from the top: name the part, as in `aws s3 ls s3://garden/photos/`.

Every key also:

- ends 30 days after you make it;
- can store 10 GiB. Only what this key itself wrote counts.

## A key that asks first

Choose **Ask before replacing or deleting** for a program you don't fully trust. The first time it replaces or deletes something, it gets the error `SlowDown`, and the app asks you under **Files**, **Buckets**.

Choose **Allow** or **Don't allow**. After you allow it, run the program again. Your yes covers that key, that kind of step and that bucket for ten minutes. If you don't answer for a day, the answer is no.

## Replace or stop a key

In the key's row:

- **Replace** makes a new key with the same rights for another 30 days, and the old one stops at once. Use it when a secret may have got out.
- **Stop** ends the key.

The row also says when the key was last used. **Settings**, **Programs** lists the keys of all your buckets.

## Buckets belong to one computer

The computer where you made a bucket is the only one that serves it and knows its keys. Your other devices don't show it, and Files doesn't list what is in it.

**Remove** beside a bucket stops its keys and stops serving it. If it was public, it no longer is. Its files are kept.

## Public buckets

A bucket is private until you choose **Make public** under it. Then anyone can fetch its files at a web address of yours, from a box that serves it. Keys and this address stay as they are. What a program stores later is public once you choose **Send changes**. [Make a bucket public](../../apps/files/public-buckets.md) shows how.

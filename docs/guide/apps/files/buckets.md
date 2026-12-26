---
title: Give a program storage with a bucket
description: An S3 address on your computer, with a key that can do only what you chose.
---

A backup tool or any other program that speaks S3 can keep its files in Commonty. You make a bucket, then a key for that one program.

![The Buckets screen: the address, a question from a key, a bucket and its keys](buckets.png)

A bucket's files are kept apart: they do not show among the folders in Files.

## Make a bucket

1. Open **Files** and click **Buckets**.
2. In **New bucket**, type a name of 3 to 63 small letters, digits and single dashes, such as `my-backups`.
3. Click **Make bucket**.

## Make a key

1. Under the bucket, fill in **What it is for**, such as `Backups`.
2. Choose what the key may do: **Read**, **Read and add**, **Read, add and replace** or **Everything, delete too**.
3. To be asked before the program replaces or deletes, choose **Ask before replacing or deleting**.
4. To keep the key to one part of the bucket, fill in **Only names starting with (empty: all)**.
5. Click **Make key**.
6. Copy the **Address**, **Access key** and **Secret, shown only now** into the program.

A key works for 30 days and can store up to 10 GB. The address works only on this computer, and only while Commonty is unlocked.

## Answer a key that asks

When a key set to ask wants to replace or delete something, the question shows at the top of Buckets. Press **Allow** or **Don't allow**. A yes holds for that step for ten minutes. After a day with no answer it counts as no. Locking the app drops the questions.

## Change or stop a key

- **Replace** stops the key and gives a new one with the same powers. Put the new access key and secret into the program.
- **Stop** ends it. The program stops working at once.
- **Remove**, on the bucket, stops all its keys. Its files are kept.

## If something goes wrong

- You lost the secret: it cannot be shown again. Press **Replace**.
- The program cannot connect: run it on this computer, with Commonty unlocked, and use the address on the Buckets screen.
- It worked and then stopped: the key's line says when it ends. Press **Replace**.

## Related

- [Add, fetch and delete files](command-line.md)

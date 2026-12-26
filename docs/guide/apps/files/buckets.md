---
title: Give a program storage with a bucket
description: An S3 address on your computer, with a key that can do only what you chose.
---

A backup tool, or any other program that speaks S3, can keep its files in Commonty. You make a bucket, then a key for that one program.

![The Buckets screen: the address, a question from a key, a bucket and its keys](buckets.png)

A bucket's files are kept apart: they do not show among the folders in Files.

## Make a bucket

1. Open **Files** and click **Buckets**.
2. In **New bucket**, at the bottom, type a name such as `my-backups`: 3 to 63 small letters, digits and single hyphens.
3. Click **Make bucket**.

## Make a key

1. Under the bucket, fill in **What it is for**, such as `Backups`.
2. Choose what the key may do: **Read**, **Read and add**, **Read, add and replace** or **Everything, delete too**.
3. Choose **Ask before replacing or deleting** to be asked each time, or leave **Never ask**.
4. To keep the key to one part of the bucket, fill in **Only names starting with (empty: all)**.
5. Click **Make key**.

## Connect the program

1. Scroll to the top of Buckets. Copy **Address**, **Access key** and **Secret, shown only now** into the program's S3 settings. The secret is not shown again.
2. Give the program the bucket's name.
3. Run it on this computer, with Commonty open and unlocked. The address answers nowhere else.

A key works for 30 days and can store up to 10 GB.

## If something goes wrong

- You lost the secret: [replace the key](bucket-keys.md).
- The program cannot connect: check that it runs on this computer, that Commonty is unlocked, and that the address is the one at the top of Buckets.
- It worked and then stopped: the key's line says when it ends. [Replace it](bucket-keys.md).

## Related

- [Answer, replace and stop keys](bucket-keys.md)
- [Make a bucket public](public-buckets.md)

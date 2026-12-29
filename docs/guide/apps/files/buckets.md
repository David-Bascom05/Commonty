---
title: Give a program storage with a bucket
description: An S3 address on your computer, with a key that can do only what you chose.
---

A backup tool, or any other program that speaks S3, can keep its files in Commonty. You make a bucket, then a key for that one program.

![The Buckets screen: the address, a question from a key, a bucket and the keys that reach it](buckets.png)

A bucket's files are kept apart: they do not show among the folders in Files.

## Make a bucket

1. Open **Files** and click **Buckets**.
2. In **New bucket**, at the bottom, type a name such as `my-backups`: 3 to 63 small letters, digits and single hyphens.
3. Click **Make bucket**.

## Make a key

1. Under the bucket, click **New key**. The form opens with the bucket switched on.
2. Type a **Name**, such as `Backups`, and choose the day it **Ends**.
3. Choose what the key may do: **Read**, **Read and add**, **Read, add and replace** or **Everything, delete too**.
4. If it may replace or delete, **Ask before replacing or deleting** has it wait for your yes each time.
5. To keep the key to one part of the bucket, fill in **Only names starting with**.
6. Click **Make key**.

The same key can reach more buckets, and [repositories too](../../developers/api-keys.md).

## Connect the program

1. Copy **Address**, **Access key** and **Secret** into the program's S3 settings. The secret is not shown again.
2. Give the program the bucket's name.
3. Run it on this computer, with Commonty open and unlocked. The address answers nowhere else.

A key works until the day you chose, 30 days if you left it, and can store up to 10 GB.

## If something goes wrong

- You lost the secret: [replace the key](bucket-keys.md).
- The program cannot connect: check that it runs on this computer, that Commonty is unlocked, and that the address is the one at the top of Buckets.
- It worked and then stopped: the key's line says when it ends. [Replace it](bucket-keys.md).

## Related

- [Answer, replace and stop keys](bucket-keys.md)
- [Give a program an API key](../../developers/api-keys.md)
- [Make a bucket public](public-buckets.md)

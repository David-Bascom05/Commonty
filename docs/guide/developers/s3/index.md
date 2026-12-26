---
title: Buckets
section: Buckets
order: 260
description: Storage your programs can use through the S3 interface, encrypted before it leaves your computer.
---

A bucket holds files for your programs. Anything that speaks S3 can use one: the AWS command line, rclone, a backup program or your own code.

Your computer answers the programs. The app encrypts what they store and keeps it on your boxes, so no box can read it.

## Start here

[Your first bucket](first-bucket.md): make a bucket and a key, store a file and get it back.

## Use it from

- [The AWS command line](aws-cli.md)
- [rclone](rclone.md)
- [Python](python.md)
- [JavaScript](javascript.md)

## Look something up

- [Address and keys](address-and-keys.md): what a key may do, and when the address answers
- [Supported calls and limits](calls.md): a table of S3's calls, the sizes and the errors

## Is a bucket what you need?

- It is for programs on the computer the app runs on. The address can't be reached from another computer, a box or a [workflow](../ci/index.md).
- It is good for up to about 4,000 files, or 5 GB. Beyond that a bucket is full.
- Many small files are slow to write, as each one is saved on its own. Put them in one archive first if you can.

To keep things between workflow runs, use [a cache](../ci/caches.md). To put a few files in your own Files, use [commonty files](../cli/files.md).

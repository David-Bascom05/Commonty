---
title: Errors
section: Programs
order: 274
description: Every kind of error a program can get from Commonty, and which ones to try again.
---

There are four kinds, one for each way in.

| Way in | What you get | The full list |
| --- | --- | --- |
| The `commonty` command | An exit code, and a message | [Exit codes and errors](../cli/errors.md) |
| `commonty issue`, `pr` and `queue` | Exit code 1, and the error as JSON | [Exit codes and errors](../cli/errors.md) |
| A bucket | An HTTP status and an S3 code | [Supported calls and limits](../s3/calls.md) |
| Git with a limited key | Git's own message | Below |

## Try again, or stop

| Error | Try again? |
| --- | --- |
| `locked` | Later, once somebody has unlocked the app |
| `denied` | No. You said no, the program may only read, or the service is off |
| `not_found` | No |
| `refused` | No. Read which rule stopped it |
| `failed` | Read the message first: the app may be closed. The step may have been done |
| S3 `ServiceUnavailable`, `OperationAborted` | Yes, after a moment |
| S3 `SlowDown` | Yes. If the key asks first, answer in the app before you do |
| S3 `AccessDenied`, `InvalidAccessKeyId` | No |
| Git: `Authentication failed` | No. The key is wrong, has ended or was revoked |
| Git: `The requested URL returned error: 403` | No. The key isn't for that repository, or may only read it |
| Nothing answers at a bucket's address | Later. The app is closed or locked, or you have no bucket |

## After a connection that broke

A command that ended halfway may have done its work. Look before you repeat it: list the files, or view the issue. Storing the same file again, or pushing the same commits again, does no harm.

---
title: Supported calls and limits
section: Buckets
order: 267
description: Which S3 calls work, which work partly and which don't, with the sizes and the errors.
---

What isn't supported answers `501 NotImplemented`, unless the table says something else.

## Files

| Call | Works | What to know |
| --- | --- | --- |
| `GetObject`, `HeadObject` | Yes | With `Range` (one range), `If-Match`, `If-None-Match` and `If-Modified-Since`. |
| `PutObject` | Yes | With `If-None-Match` and `If-Match`. |
| `DeleteObject`, `DeleteObjects` | Yes | Up to 1,000 at once. |
| `CopyObject` | Yes | Within a bucket. A key is for one bucket, so it can't copy between two. |
| `ListObjectsV2`, `ListObjects` | Yes | Up to 1,000 at a time. |
| `CreateMultipartUpload`, `UploadPart`, `UploadPartCopy`, `CompleteMultipartUpload`, `AbortMultipartUpload` | Yes | Locking the app loses the uploads that aren't complete. |
| `ListParts`, `ListMultipartUploads` | Partly | Only the key's own uploads, all in one answer. |
| `GetObjectTagging` | Partly | Always says there are none. |
| `PutObjectTagging` | No | |
| `GetObjectAttributes`, `RestoreObject`, `SelectObjectContent` | No | |
| `GetObjectAcl`, `PutObjectAcl` | No | An ACL sent with `PutObject` is ignored. It makes nothing public. |

## Buckets

| Call | Works | What to know |
| --- | --- | --- |
| `ListBuckets` | Yes | Shows the key's own bucket. The creation date is always 1970. |
| `HeadBucket`, `GetBucketLocation` | Yes | |
| `CreateBucket` | Partly | Succeeds if the bucket is there. It makes none: use the app. |
| `DeleteBucket` | No | Answers `AccessDenied`. Use the app. |
| `GetBucketVersioning` | Partly | Always says it is off. |
| Versions, lifecycle, policies, CORS, website, replication, object lock, notifications, logging | No | |

## Around a request

| Feature | Works | What to know |
| --- | --- | --- |
| Signature version 4 | Yes | In the header, in a link, and in chunks. |
| Presigned links | Yes | At most 7 days. |
| Metadata (`x-amz-meta-…`), content type, encoding, language, disposition, `Cache-Control` | Yes | Kept and given back. |
| Checksums | Partly | CRC32, SHA-256 and `Content-MD5` are checked. Others are ignored. |
| Encryption headers (SSE) | No | Files are always encrypted before they leave your computer. |
| Storage class | No | Ignored. |
| Signature version 2, form uploads, the bucket in the host name | No | They fail with another error. |

## Limits

| What | At most |
| --- | --- |
| A file sent in one request, or one part | 128 MiB |
| A file sent in parts | 1 GiB |
| All parts waiting to be completed, on this computer | 1 GiB |
| Smallest part, but for the last | 5 MiB |
| A file's name | 1,024 bytes |
| What one key may store | 10 GiB |
| A bucket | About 4,000 files, or 5 GB |
| How long a key lasts | 30 days |
| Clock difference | 15 minutes |

A name can't start or end with `/`, hold `//` or `\`, have a part that is `.` or `..`, or start with `.bucket/`. So a program that marks a folder with an empty file named `folder/` gets `InvalidArgument`.

Files are read and written whole in the app's memory. A 500 MB file needs that much while it is on its way.

## Errors

| Code | Status | What to do |
| --- | --- | --- |
| `InvalidAccessKeyId` | 403 | The key was stopped, replaced or mistyped. |
| `SignatureDoesNotMatch` | 403 | The secret is wrong. |
| `RequestTimeTooSkewed` | 403 | Set this computer's clock. |
| `AccessDenied` | 403 | The key may not do this, it has ended, the name is outside its part, you said no, or no bucket has this name. A bucket that isn't there looks like one the key may not use. |
| `QuotaExceeded` | 403 | The key has stored its 10 GiB. |
| `NoSuchKey` | 404 | No such file. |
| `OperationAborted` | 409 | The file kept changing. Try again. |
| `PreconditionFailed` | 412 | `If-Match` or `If-None-Match` didn't hold. |
| `EntityTooLarge` | 400 | Send the file in parts. |
| `EntityTooSmall` | 400 | A part other than the last is under 5 MiB. |
| `InvalidArgument` | 400 | Often a name a file can't have. |
| `SlowDown` | 503 | The key waits for your answer in the app, it asked too often, or too much is waiting to be completed. |
| `ServiceUnavailable` | 503 | The files couldn't be reached. Try again. |
| `NotImplemented` | 501 | See the tables above. |

If nothing answers at all, the app is closed or locked, or you have no bucket yet.

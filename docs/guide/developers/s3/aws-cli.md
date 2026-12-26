---
title: The AWS command line
section: Buckets
order: 263
description: Set up a profile, copy folders, make a link, and avoid writing over a file.
---

## Set up a profile

With a profile you don't export anything, and your other AWS settings stay as they are. Put your own key in place of this one:

```sh
aws configure set endpoint_url http://127.0.0.1:41731 --profile commonty
aws configure set region us-east-1 --profile commonty
aws configure set aws_access_key_id CMTYEXAMPLEKEY234567 --profile commonty
aws configure set aws_secret_access_key cmty_sk_PASTE-YOUR-SECRET-HERE --profile commonty
aws configure set s3.signature_version s3v4 --profile commonty
export AWS_PROFILE=commonty
```

`endpoint_url` in a profile needs AWS CLI 2.13 or 1.29, or later. With an older one, add `--endpoint-url http://127.0.0.1:41731` to every command. The line about the signature is for version 1, whose links don't work without it.

## Copy a folder

```sh
mkdir -p site/css
echo "<h1>Garden</h1>" > site/index.html
echo "h1 { color: green }" > site/css/main.css
aws s3 sync site s3://garden/site --no-progress | sort
```

```text
upload: site/css/main.css to s3://garden/site/css/main.css
upload: site/index.html to s3://garden/site/index.html
```

Run it again and it sends only what changed. `--delete` also removes files that are gone from the folder.

## List

```sh
aws s3 ls s3://garden/site/ --recursive
```

```text
2026-05-02 09:14:07         20 site/css/main.css
2026-05-02 09:14:07         16 site/index.html
```

## Make a link

A link lets a program without the key fetch one file. It works on this computer only, for at most 7 days, and ends with its key:

```sh
link=$(aws s3 presign s3://garden/site/index.html --expires-in 600)
curl -s "$link"
```

```text
<h1>Garden</h1>
```

## Don't write over a file

`--if-none-match '*'` stores a file only if the name is free. It needs an AWS CLI from 2025 or later. Here the name is taken:

```sh
aws s3api put-object --bucket garden --key site/index.html --body site/css/main.css --if-none-match '*' || echo "Not stored"
```

```text

An error occurred (PreconditionFailed) when calling the PutObject operation: A condition did not hold
Not stored
```

## Large files

`aws s3 cp` sends a large file in parts by itself. One file can be up to 1 GiB, and the parts wait in the app's memory until the last one arrives: [Supported calls and limits](calls.md) says more.

---
title: Your first bucket
section: Buckets
order: 261
description: Make a bucket and a key, store a file from a terminal, and get it back.
---

You need the Commonty app, open and unlocked, and the [AWS command line](https://aws.amazon.com/cli/). You don't need an account with Amazon.

## 1. Make a bucket

In the app, open **Files**, then **Buckets**. Under **New bucket** type `garden`, and press **Make bucket**.

A name is 3 to 63 small letters, digits and single hyphens.

## 2. Make a key

Under your bucket, type what the key is for, such as `Trying it out`. Choose **Everything, delete too**, and press **Make key**.

The app shows an address, an access key and a secret. It shows the secret only now, so leave the screen open for the next step.

## 3. Tell your terminal

Put your own access key and secret in place of these:

```sh
export AWS_ENDPOINT_URL=http://127.0.0.1:41731
export AWS_ACCESS_KEY_ID=CMTYEXAMPLEKEY234567
export AWS_SECRET_ACCESS_KEY=cmty_sk_PASTE-YOUR-SECRET-HERE
export AWS_DEFAULT_REGION=us-east-1
```

Commonty has no regions, but the program wants one. Any will do.

## 4. Store a file

```sh
echo "Beans in the north bed" > plan.txt
aws s3 cp plan.txt s3://garden/plan.txt --no-progress
```

```text
upload: ./plan.txt to s3://garden/plan.txt
```

## 5. Get it back

```sh
aws s3 ls s3://garden/
aws s3 cp s3://garden/plan.txt back.txt --no-progress
cat back.txt
```

```text
2026-05-02 09:14:07         23 plan.txt
download: s3://garden/plan.txt to ./back.txt
Beans in the north bed
```

That file is now encrypted on your boxes.

## 6. Tidy up

```sh
aws s3 rm s3://garden/plan.txt
```

```text
delete: s3://garden/plan.txt
```

When you are done with the key, press **Stop** beside it in the app. It stops working at once.

## Next

- [Address and keys](address-and-keys.md): give each program a key that can do only what it needs
- [The AWS command line](aws-cli.md): folders, links and large files

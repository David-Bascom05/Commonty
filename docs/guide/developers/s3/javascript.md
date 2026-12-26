---
title: JavaScript
section: Buckets
order: 266
description: Store, read and list files from Node with Amazon's S3 library.
---

This is for Node. A page in a browser can't reach a bucket.

## Set it up

```sh
npm install @aws-sdk/client-s3
```

Keep the key out of your code. Put your own in place of this one:

```sh
export AWS_ACCESS_KEY_ID=CMTYEXAMPLEKEY234567
export AWS_SECRET_ACCESS_KEY=cmty_sk_PASTE-YOUR-SECRET-HERE
```

## Store, read and list

```sh
cat > store.mjs <<'EOF'
import { S3Client, PutObjectCommand, GetObjectCommand, ListObjectsV2Command } from "@aws-sdk/client-s3";

const s3 = new S3Client({
  endpoint: "http://127.0.0.1:41731",
  region: "us-east-1",
  forcePathStyle: true,
});

await s3.send(new PutObjectCommand({ Bucket: "garden", Key: "beds/south.txt", Body: "peas" }));

const found = await s3.send(new GetObjectCommand({ Bucket: "garden", Key: "beds/south.txt" }));
console.log(await found.Body.transformToString());

const list = await s3.send(new ListObjectsV2Command({ Bucket: "garden", Prefix: "beds/" }));
for (const file of list.Contents ?? []) console.log(file.Key, file.Size);
EOF
node store.mjs
```

```text
peas
beds/south.txt 4
```

`forcePathStyle` puts the bucket's name in the path. Without it the library looks for a computer named `garden.127.0.0.1`.

A list has at most 1,000 files. When `list.IsTruncated` is true, ask again with `ContinuationToken: list.NextContinuationToken`.

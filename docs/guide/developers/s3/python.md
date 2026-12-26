---
title: Python
section: Buckets
order: 265
description: Store, read, list and delete files from Python with boto3.
---

Use [boto3](https://boto3.amazonaws.com/v1/documentation/api/latest/index.html), Amazon's library, with your bucket's address.

## Set it up

```text
python3 -m venv venv && . venv/bin/activate
pip install boto3
```

Keep the key out of your code. Put your own in place of this one:

```sh
export AWS_ENDPOINT_URL=http://127.0.0.1:41731
export AWS_ACCESS_KEY_ID=CMTYEXAMPLEKEY234567
export AWS_SECRET_ACCESS_KEY=cmty_sk_PASTE-YOUR-SECRET-HERE
export AWS_DEFAULT_REGION=us-east-1
```

boto3 reads these. An older one that ignores `AWS_ENDPOINT_URL` needs `boto3.client("s3", endpoint_url="http://127.0.0.1:41731")`.

## Store, read and list

```sh
cat > store.py <<'EOF'
import boto3

s3 = boto3.client("s3")

s3.put_object(Bucket="garden", Key="beds/north.txt", Body=b"beans",
              ContentType="text/plain", Metadata={"sown": "may"})

found = s3.get_object(Bucket="garden", Key="beds/north.txt")
print(found["Body"].read().decode(), found["ContentType"], found["Metadata"])

for page in s3.get_paginator("list_objects_v2").paginate(Bucket="garden", Prefix="beds/"):
    for file in page.get("Contents", []):
        print(file["Key"], file["Size"])
EOF
python3 store.py
```

```text
beans text/plain {'sown': 'may'}
beds/north.txt 5
```

## Change a file only if nobody else did

Two programs that read, change and write the same file can lose each other's work. Send the ETag you read, and the write fails if the file has changed since. This needs a boto3 from 2025 or later:

```sh
cat > change.py <<'EOF'
import boto3
from botocore.exceptions import ClientError

s3 = boto3.client("s3")
found = s3.get_object(Bucket="garden", Key="beds/north.txt")

# somebody else writes in between
s3.put_object(Bucket="garden", Key="beds/north.txt", Body=b"peas")

try:
    s3.put_object(Bucket="garden", Key="beds/north.txt", Body=b"more beans", IfMatch=found["ETag"])
except ClientError as e:
    print(e.response["Error"]["Code"])
EOF
python3 change.py
```

```text
PreconditionFailed
```

Read the file again and try once more.

## Make a link

A link lets a program without the key fetch one file, on this computer, for at most 7 days. boto3 signs links in an old way unless you ask for version 4:

```sh
cat > link.py <<'EOF'
import boto3
from botocore.config import Config
from urllib.request import urlopen

s3 = boto3.client("s3", config=Config(signature_version="s3v4"))
link = s3.generate_presigned_url("get_object", Params={"Bucket": "garden", "Key": "beds/north.txt"}, ExpiresIn=600)
print(urlopen(link).read().decode())
EOF
python3 link.py
```

```text
peas
```

## Delete

```sh
python3 -c 'import boto3; boto3.client("s3").delete_object(Bucket="garden", Key="beds/north.txt")'
```

Deleting a file that isn't there is not an error, as on S3.

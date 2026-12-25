---
title: rclone
section: Buckets
order: 264
description: Set up rclone for a bucket, copy a folder both ways and check the copy.
---

[rclone](https://rclone.org) copies and compares folders.

## Set it up

Put your own key in place of this one:

```sh
rclone config create commonty s3 provider=Other endpoint=http://127.0.0.1:41731 access_key_id=CMTYEXAMPLEKEY234567 secret_access_key=cmty_sk_PASTE-YOUR-SECRET-HERE > /dev/null
```

This keeps the key in rclone's configuration file. Anyone who can read that file can use the key.

## Copy a folder

```sh
mkdir -p notes/2026
echo "Water on Friday" > notes/2026/may.txt
echo "Order seeds" > notes/todo.txt
rclone copy notes commonty:garden/notes
rclone ls commonty:garden/notes | sort
```

```text
       12 todo.txt
       16 2026/may.txt
```

`rclone sync` also deletes what is gone from the folder. Try it with `--dry-run` first.

## Check the copy

```sh
rclone check --download notes commonty:garden/notes 2>&1 | grep -o "0 differences found"
```

```text
0 differences found
```

`--download` compares the content of the files, not only their sums.

## Get it back

```sh
rclone copy commonty:garden/notes restored
cat restored/2026/may.txt
```

```text
Water on Friday
```

## Good to know

- `rclone mount` and other commands that write many small changes are slow: each change is saved on its own.
- `rclone copy` keeps a file's own date, as S3 metadata.
- Empty folders are not copied. A bucket has only files.

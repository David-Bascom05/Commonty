# Our build cache in Commonty

CI keeps some of its big inputs in a bucket of ours (buckets.md). **Proposed;
nothing here is built.** GitHub's copy stays. Commonty's is tried first, for a
short time only.

## What it can hold

| What | Size | In the bucket |
| --- | --- | --- |
| Compiled crates (tests/prebuilt.json) | 2.2 GB | yes, first |
| The full Ubuntu image (stored.sh) | 20 GB | after Large spaces |
| Cargo caches | 7 GB | no |

- One bucket today is one 16 MiB list, about 5 GB of files. Crates fit. The
  image needs **Large spaces** (buckets.md), a new storage format that waits for
  David. Nothing else here needs it.
- Cargo caches have no hash in the repository: each is built from that day's
  sources. They fail the rule below, so they stay in GitHub's cache.

## The bucket

- `ci-cache`, files named `sha256/<hex>`, parts of 256 MiB.
- Cap 4 GB, so about two sets of crates. After writing, main's job deletes
  what is older than 14 days, then the oldest until under the cap.
- **Copies:** storage keeps every shared file as 2 of 3 pieces, on three homes
  where there are three. 4 GB takes 6 GB of disk. Fewer copies would be a new
  format, so we pay it.
- **Not precious:** home-loss protection is off, so nothing extra is kept now.
  When it is turned on, storage needs a way to leave this bucket out. There is
  none yet.
- **Disk would fill today:** removing a shared file leaves its pieces and the
  old list on the boxes. Deleting both is new code, with no format change.

## Reading

One of David's boxes holds the bucket ("S3 on your own box"), keeps a whole
copy on its disk, and answers reads of it without a key, through its tunnel.
The files are public: they are built from a public repository.

**The home's upload line is the limit.** 20 jobs taking the crates at once
pull 44 GB. These are sums, not measurements:

| Home upload | Each job gets | All 20 done in |
| --- | --- | --- |
| 40 Mbit/s | 0.25 MB/s | 2 h 30 min |
| 300 Mbit/s | 1.9 MB/s | 20 min |
| 1 Gbit/s | 6 MB/s | 6 min |

GitHub's own download is likely under a minute. **So without a cache in front,
ours will mostly lose and jobs will take GitHub's.**

With Cloudflare caching these addresses, the home sends each file once to each
of its data centres that asks. With three, that is 7 GB after a change (22 min
at 40 Mbit/s, under 1 min at 1 Gbit/s) and nothing after. Turning it on is a
Cloudflare change, and its terms limit caching big files: David checks both.

## Writing

- Only main writes. A limited key for `ci-cache` alone (put, list, delete, at
  most 4 GB, ends in a year), which David makes in the app and saves as a
  GitHub secret in an environment only `main` may use.
- Uploads are in parts of 64 MiB, under the tunnel's limit on one request.

## Using a file

1. The job knows the SHA-256 from the repository, and asks for that name.
2. It gives up if not connected in 5 s, if under 10 MB/s for 10 s, or after
   4 min in all. It never retries.
3. It checks the hash. A wrong or short file is thrown away.
4. On any failure it takes GitHub's copy, as today, or builds. No step here
   can fail a run.

## Threats

| Threat | Met by |
| --- | --- |
| A wrong file, from a box or the write key | the hash in the repository |
| The write key leaks | one bucket, a size cap, an end date; cancel it. The worst is a slower run |
| A pull request writes | it never gets the secret |
| A box away, slow or lying about size | the time limits; the expected size is checked |
| Strangers download to use up the home's line | the box's limits per address and per month |

## To decide

1. **The home box's upload speed**, to be measured.
2. **The cache in front.** Without it this proves storage, not speed.
3. **Large spaces**, only if the image should be here.

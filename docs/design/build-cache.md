# Our build cache in Commonty

CI keeps some of its big inputs in a bucket of ours (buckets.md). GitHub's
copy stays. Commonty's is tried first, for a short time only.

## The bucket: kept by one box

`ci-cache` is a **bucket a box keeps itself**: plain files on that box's disk,
behind S3 and limited keys. It is not in Commonty's storage.

- **One copy.** These files can be made again. 4 GB takes 4 GB.
- **Never precious:** nothing of it is in storage, so no repair, history or
  home-loss protection ever counts it.
- **No new storage format**, and no Large spaces.
- Why not a bucket over storage: it keeps 1.5 times the bytes, holds about
  5 GB in one list (the image would not fit), removes no pieces when a file
  goes, and a box cannot yet write one (that takes a new kind of writer in the
  accounts' rules).
- Lost box or disk: CI takes GitHub's copy until main's next run fills it.

## What goes in

| What | Size | In the bucket |
| --- | --- | --- |
| Compiled crates (tests/prebuilt.json) | 2.2 GB | yes, first |
| The full Ubuntu image (stored.sh) | 20 GB | later: room for it, but the home line (below) |
| Cargo caches | 7 GB | no |

- Cargo caches have no hash in the repository: each is built from that day's
  sources. They fail the rule below, so they stay in GitHub's cache.
- The box takes files of 256 MiB at most, so a part is kept as pieces,
  `sha256/<hex of the part>.000` and on; the job joins them and checks the hash.
- 4 GB is kept, almost two sets of crates. After writing, main's job deletes what
  is older than 14 days, then the oldest until under the cap.

## Reading

The box answers reads of the bucket without a key, through its tunnel. The
files are public: they are built from a public repository.

**The home's upload line is the limit.** 20 jobs taking the crates at once
pull 44 GB. These are sums, not measurements:

| Home upload | Each of 20 jobs gets | What happens |
| --- | --- | --- |
| 40 Mbit/s | 0.25 MB/s | gives up after 10 s, takes GitHub's |
| 300 Mbit/s | 1.9 MB/s | gives up after 10 s, takes GitHub's |
| 1 Gbit/s | 6 MB/s | gives up after 10 s, takes GitHub's |
| 2 Gbit/s | 12 MB/s | served, in 3 min |

A job gives up under 10 MB/s. GitHub's own download is likely under a minute.
**So without a cache in front, ours holds the files but jobs mostly take
GitHub's.** Each run that gives up still costs 10 s of the line, 0.4 GB at
300 Mbit/s.

With Cloudflare caching these addresses, the home sends each file once to each
of its data centres that asks. With three, that is 7 GB after a change (22 min
at 40 Mbit/s, under 1 min at 1 Gbit/s) and nothing after. Turning it on is a
Cloudflare change, and its terms limit caching big files: David checks both.

## Writing

- Only main writes, once a week and by hand after the crates change. A limited
  key for `ci-cache` alone (read, list, add, replace, delete; at most 10 GB,
  room for the new set beside the old; ends in a year). David makes it on the box
  (`commonty-s3-box key`), sees the secret once, and saves it as a GitHub
  secret in an environment only `main` may use.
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
| Strangers download to use up the home's line | a monthly cap on bytes, and 32 downloads at once |
| Strangers send bodies to fill the box's memory | the signature is checked from the headers before a body is read |

## What a stranger can do

1. **Read** any file of `ci-cache` whose name they know (names are hashes in the
   public repository); no listing, no other bucket. Put only public files there.
2. **Write or fill the disk:** not without the key; a body is not even read.
3. **Poison:** CI checks each part's SHA-256 against the one committed in the
   repository (no signature); a wrong file means GitHub's copy.
4. **Spend the home's upload:** up to the cap, 500 GB a month (about 225 jobs'
   worth of crates); then, or with all 32 downloads held, CI takes GitHub's.
5. **Not guarded:** no limit by address, and a month's cap can be used up by
   requests that are dropped at once. The cost is the cache, never a run.

## To decide

1. **The home box's upload speed**, to be measured.
2. **The cache in front.** Without it this proves storage, not speed.
3. **Which box**, and its tunnel's address.

## Built and not yet

Built, tried on this computer only: `commonty-s3`; the box's program and
service (`commonty.buildCache`, off); CI asking the cache first once the
variable `COMMONTY_CACHE` is set; the weekly filling job, which puts the parts
pinned today.

To switch on: a tunnel and its token for the box, `buildCache` in its
settings, the key made there and saved as the secrets
`COMMONTY_CACHE_KEY_ID` and `COMMONTY_CACHE_KEY_SECRET` in the environment
`cache-write` (main only), and the variable.

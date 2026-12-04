# Storage speed

Measured with `cargo bench -p commonty-storage` (`store/benches/speed.rs`) on
2026-12-03 on the owner's laptop: 16 threads, NVMe disk, 512 MB of random data,
best of 3 runs, repeated over three sittings with other work running (load
about 2.7); ranges show the spread. The device and three boxes were
directories on the same disk, with the page cache warm. `BENCH_MB=<n>` changes
the size.

| Measure (docs/design/storage.md) | Target | Measured | |
| --- | --- | --- | --- |
| Encrypting and splitting (chunk, name, compress, seal, pack, 2+1 split, piece hashes) | > 1 GB/s | 1341–1414 MB/s on random data (2026-12-03, with compression and Padmé padding) | met, with little margin under load |
| The same on log text (compresses to 20%) | | 2528–2675 MB/s | |
| Listing 10,000 files from the local index | < 100 ms | 0.71–0.78 ms (3.0–6.1 ms including opening the index and replaying its log) | met |
| A movie starting: first 64 KB from the middle of a 512 MB file, on a device that never saw it | < 1 s | 0.65–0.76 ms | met (local boxes; no network in this test) |
| A file already on the device | disk speed | 4184–4635 MB/s with the codec byte (5549–8179 before; the plain read of the cache was also slower in that sitting, 9.8–11.8 GB/s) | met: faster than the NVMe reads cold |
| Saving | done on the device at once | 1024–1058 MB/s to the device's cache | met |

The parts, for where time goes:

```
chunking (FastCDC, 64 MB segments in parallel)   15941-18140 MB/s
naming (keyed BLAKE3)                            38658-44484 MB/s
sealing (XChaCha20-Poly1305, all threads)         4838-5494 MB/s
splitting 2+1 and hashing pieces                  2444-2512 MB/s
one thread: sealing                               1706-1828 MB/s
one thread: Reed-Solomon 2+1                      4591-6109 MB/s
upload to 3 boxes on the same disk (2+1)           160-498 MB/s
whole file read back from the boxes               3603-4459 MB/s
10,000 small saves, one after another             13.5 s with the index log (40-43 s rewriting the catalog each time)
```

Notes on the numbers:

- Compression (zstd level 1) is tried on the first 64 KB of a chunk; a chunk
  that does not shrink there by about 3% is stored raw with no more work, so
  random data, photos and video cost only that sample. Compressible data is
  faster to save than random data: less to seal, pack and split. Every
  sealed chunk is padded to its Padmé length (at most 12% more), which cost
  random data about 3%.
- Reading now decrypts each chunk in its own buffer and copies (or
  decompresses) it into place: one copy more than before codecs, for the
  codec byte at the front of the sealed payload.

- "A file on the device" first measured 1.7 GB/s; reading each chunk's
  ciphertext straight into its place in the output and decrypting it there
  (no buffer per chunk, no concatenation) took it to 5.5-8.2 GB/s. The plain
  read of a cache file (12-22 GB/s) is the page cache, memory speed; a cold
  NVMe reads a few GB/s, so the decrypting read is no longer the slow part.
- The whole save pipeline in memory is above 1 GB/s but with little margin:
  its stages run one after another, and packing sealed chunks into bundles is
  a single-threaded copy. Overlapping the stages would add headroom.
- Uploading to directories on the same disk is limited by the fsync after
  every piece and record (three per bundle, written in parallel). Real boxes
  are behind a network, which is slower than this anyway.
- Small saves took about 4 ms each while the whole catalog was rewritten and
  synced on every save. With the append-only index log each save appends one
  record and syncs it: 1.35 ms, which is the fsync. Opening the index replays
  the log, so opening and listing 10,000 files went from 3 ms to 6 ms.
- Reading from boxes in the house and from boxes elsewhere could not be
  measured here: there is no network layer yet (the relay is later work). The
  range-read path fetches only the blocks of the data pieces it needs (a 100 KB
  read from a 64 MB file fetched under 5 MB in `random_access_reads_only_what_it_needs`).

## The targets as checks (2026-12-03)

`nix build .#checks.x86_64-linux.storage-speed` runs `store/tests/speed.rs`
alone, one test at a time (the tests are ignored in the ordinary run). Each
is held against a yardstick measured in the same run, at half the ratio the
laptop showed, so a slower or busier machine passes and code twice as slow
fails. Each figure is the best of 3-5 runs, taken in three sittings.

| Measure | Yardstick | Laptop ratio | Fails below | Measured (cargo, load ~14) | Measured (Nix build, other builds running) |
| --- | --- | --- | --- | --- | --- |
| Encrypting and splitting, 256 MB random | the cipher alone over the same bytes, every thread (13-15 GB/s) | 0.10 | 0.05 of it | 1280-1461 MB/s | 791-820 MB/s (1 GB/s not met in that sitting) |
| A file on the device | a plain read of its cache files (16-22 GB/s) | 0.24 | 0.12 of it | 4862-5198 MB/s | 4050-4260 MB/s |
| Listing 10,000 files | 100 ms | | 100 ms | 0.80-0.84 ms (open + list 8-9 ms) | 0.63-0.71 ms (7.4-8.0 ms) |
| A movie starting, boxes on this disk | 1 s | | 1 s | worst of 3: 2.75 ms | 1.61 ms |

Over a network, `nix build .#checks.x86_64-linux.storage-speed-net` (the
machines of the `storage-boxes` test: four boxes in two homes, a laptop, the
Worker as relay; `tests/storage/speed-net.py`). The VMs' network is a QEMU
virtual LAN, much slower than gigabit, so reads are held against plain TCP
from the same box, measured first; each measure three times:

| Measure | Check | 2026-12-03 (three runs; the last passed whole) |
| --- | --- | --- |
| Plain TCP from a box in the house (yardstick) | | 22.9-24.6 MB/s |
| Reading from boxes in the house (256 MB, 2 boxes, a new device) | >= min(0.4 x TCP, 55 MB/s) | 17.2-20.1 MB/s (0.73-0.84 of TCP) |
| A movie starting, house (first 64 KB from the middle, command start to end) | < 1 s | 0.097-0.136 s |
| A movie starting through the relay (boxes in the other home only) | < 1 s | 0.099-0.380 s |
| Reading through the relay (64 MB) | not checked | 7.5-12.0 MB/s |
| A device back after a week away (700 changes of another device; files aside) | < 10 s | 1.08-2.02 s |

Gigabit ("about 110 MB/s") cannot be shown in these VMs; the check says
reads take most of what the link gives. Reading from boxes elsewhere ("what
their upload allows") needs real links and is measured, not checked.

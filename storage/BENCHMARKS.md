# Storage speed

Measured with `cargo bench -p commonty-storage` (`store/benches/speed.rs`) on
2026-12-03 on the owner's laptop: 16 threads, NVMe disk, 512 MB of random data,
best of 3 runs. The device and three boxes were directories on the same disk,
with the page cache warm. `BENCH_MB=<n>` changes the size.

| Measure (docs/design/storage.md) | Target | Measured | |
| --- | --- | --- | --- |
| Encrypting and splitting (chunk, name, seal, pack, 2+1 split, piece hashes) | > 1 GB/s | 1388 MB/s | met |
| Listing 10,000 files from the local index | < 100 ms | 0.71 ms (3.6 ms including opening the index from disk) | met |
| A movie starting: first 64 KB from the middle of a 512 MB file, on a device that never saw it | < 1 s | 0.70 ms | met (local boxes; no network in this test) |
| A file already on the device | disk speed | 1680 MB/s | see below |
| Saving | done on the device at once | 1054 MB/s to the device's cache | met |

The parts, for where time goes:

```
chunking (FastCDC, 64 MB segments in parallel)   17499 MB/s
naming (keyed BLAKE3)                            44484 MB/s
sealing (XChaCha20-Poly1305, all threads)         5494 MB/s
splitting 2+1 and hashing pieces                  2512 MB/s
one thread: sealing                               1814 MB/s
one thread: Reed-Solomon 2+1                      6109 MB/s
upload to 3 boxes on the same disk (2+1)           160 MB/s
whole file read back from the boxes               1590 MB/s
10,000 small saves, one after another               42 s
```

Notes on the numbers:

- "A file on the device" reads at 1.7 GB/s, decrypting as it goes. The plain
  read of the same cache file reached 11.9 GB/s, but that is the page cache,
  memory speed, not the disk. This laptop's NVMe reads at a few GB/s cold, so
  reading a file on the device is close to disk speed but probably below it on
  a fast NVMe. The read path copies twice (cache to chunk buffer, chunk to
  file buffer); see NOTES.md.
- Uploading to directories on the same disk is limited by the fsync after
  every piece and record (three per bundle, written in parallel). Real boxes
  are behind a network, which is slower than this anyway.
- Small saves take about 4 ms each because the whole catalog is rewritten and
  synced on every save; see NOTES.md.
- Reading from boxes in the house and from boxes elsewhere could not be
  measured here: there is no network layer yet (the relay is later work). The
  range-read path fetches only the blocks of the data pieces it needs (a 100 KB
  read from a 64 MB file fetched under 5 MB in `random_access_reads_only_what_it_needs`).

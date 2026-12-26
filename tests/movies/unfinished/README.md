# Unfinished: measuring tools and numbers for the jumps

Left by the session that worked on this branch until 26 December 2026. Nothing
here is run by CI. The scripts ran from one scratch folder, named by `S`, and
expect the built app and copies of jumps.py and jump-film.sh there.

- `sim.mjs <repo> <film.mp4> <from> <to> <jumps>`: the direct reader (video.js)
  in a simulated window, with late events. Found both ways a film got stuck.
- `why.py <run>`: the steps of each bad jump of a `hand2.sh` run.
- `hand2.sh`: jumps.py by hand over all films. `walk-only.sh`: the player's
  part of the window walk. `kinds.sh`: a short jump back per kind of file.
- `env.sh`: no live address is reached. Source it before any of them.

## A short jump back, per kind of file

Software drawing and decoding, no graphics chip. Median of three jumps,
one run each, at 3049197c4 with the look at the kept picture moved
(a5529b34d). The walk allows 150 ms. "Told": the window
reports the new picture; "walk" adds the page's own next drawing.

| File | Key frame every | Told | Walk |
|---|---|---|---|
| H.264 720p MP4 | 2 s | 137 ms | 195 ms |
| H.264 720p MKV | 2 s | 134 ms | 208 ms |
| H.264 720p MP4 | 10 s | 239 ms | 293 ms |
| H.264 720p MKV | 10 s | 281 ms | 345 ms |
| H.264 1080p MP4 | 10 s | 436 ms | 511 ms |
| HEVC 720p MP4 | 2 s | 254 ms | 335 ms |
| HEVC 720p MP4 | 10 s | 257 ms | 347 ms |
| HEVC 720p MKV | 10 s | 278 ms | 342 ms |

AV1 was not measured.

# Pages, a mock

How Pages could look and work, with made-up data. Nothing here ships and nothing is saved.

Open `index.html` from the disk, or run `python3 -m http.server` at the top of the repository and go to `/docs/design/mockups/pages/`. `?dark` and `?light` choose the look, and so does Ctrl+Shift+L. The day is always 24 December 2026.

- Colours, type and icons are the kit's. The kit has no dark look yet: the dark colours are at the top of `pages.css`.
- `icons.css` is written by `node icons.mjs`: a page opened from the disk may not read a mask from another file.
- `node walk.mjs` goes through it and checks what happens, with how long it takes; `--pictures` writes `pictures/`. It needs Playwright, which this repository does not have.
- Stand-ins: the PDF view, the video and sound players, sharing, "Copy link" and what a web address turns into.

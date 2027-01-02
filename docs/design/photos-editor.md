# Photos: the editor, as built

What [photos.md](photos.md) asks for under Editing, Adjust and Programs and
services, as far as it is built: how, what was measured, and what is open.

## The places for a tool

- **An edit** (`core/photos/core/src/recipe.rs`) keeps each tool by its name with a
  version of its own (`tools.rs`, `TOOLS`). What this version does not know is kept as
  it came, not drawn, and said (`Recipe::newer`). A tool that `hides` something and
  cannot be drawn keeps the photo from being shown.
- **Drawing** (`core/photos/render/src/stages.rs`, `STAGES`): every stage works on the whole
  photo as taken, in linear light, in one order for the preview and the export. What is
  measured of the photo is measured on `See::small`. `drawn` (`edit.rs`) gives an edit's
  pixels, for a file, the deep zoom and a collage alike.
- **The page** (`app/web/screens/photos/tabs.js`, `TABS`): a tab is a file of its own.
- **Programs** (`core/photos/render/src/ask.rs`, `ASKS`): a tool by its name. `Seen` is what a tool
  may look at: the photo, a selection in it, a kept look, another photo, each only as far as
  the program reaches.

## `photos.edit`

`photos.edit { id, was?, preview?, <tool>: {...} }`: `was` is the number of the edit it is made
on (0: none), `preview` gives the picture and saves nothing. It has a permission of its own,
"Edit photos", beside "Read" and "Read and add". Each thousand edits of a program is asked
about. Tools draw on the library as it stood: however long one takes, nothing waits for it.

- `adjust` takes each tool below by name, a number for a slider, and `auto` from 0 to 100, which
  sets Auto's sliders first. It answers with what is set and `graph`: the parts of the photo
  that are black and too bright, in hundredths, and the average light and colour. The graph is
  of the photo with its tools, before the crop, an older filter and the marks.
- `like: "<id>"` takes another photo's light and colour. Only tools named in
  `core/photos/core/src/given.rs` go; what stays behind (crop, marks, masks, what was taken out) is
  named in the answer as `left`.
- `also: ["<id>", ...]` does the same to more photos. Each is saved as a new copy, so undoing it
  all is taking the copies away. None is begun unless the program may edit them all. One that
  fails after that is named with why, beside those that were made.

## Adjust: what each tool holds

| Tool | Kept as |
|---|---|
| `exposure` | `{ "v": 1, "amount": n }`, in stops, -5 to 5 |
| `sharpen`, `noise` | the same, 0 to 100 |
| `contrast`, `highlights`, `shadows`, `whites`, `blacks`, `temperature`, `tint`, `vibrance`, `saturation`, `clarity`, `dehaze` | the same, -100 to 100 |
| `curves` | `{ "v": 1, "light": [[x, y], ...], "red": ..., "green": ..., "blue": ... }`: 2 to 16 points each from 0 to 1, left to right, 0.005 apart or more; one left out is straight |
| `mixer` | `{ "v": 1, "red": [hue, saturation, lightness], ... }`, each -100 to 100; red, orange, yellow, green, aqua, blue, purple, magenta |

Code: `core/photos/core/src/adjust.rs` (what they take), `core/photos/render/src/adjust/` (how they
draw). All of them are drawn in one pass, in this order: haze; temperature, tint and exposure;
highlights, shadows and clarity by a place's surroundings; contrast, whites, blacks and the
curve of light; the mixer, vibrance and saturation in OKLab; the curves of red, green and blue,
last so that a photo in grey can be toned.

- **Surroundings** are measured on the whole photo at 512 pixels. Each place takes the mean of
  the nine windows that hold it, the calm ones counting most, so beside an edge only its own
  side counts (the idea of Yin, Gong and Qiu's side window filter, 2019).
- **Dehaze** takes one amount for the whole photo. One for each place made light edges up to 27
  levels high round what is near. A photo without haze changes less the darker a place is, and no
  shadow goes to black.

## Saving an edit

Save makes a copy: an entry of its own with the recipe and the photo it was made of. A copy in
no album is changed itself when it is opened and saved again. One in an album stays there as it
is: Save asks as the first time, and makes one more. `photos.edit` follows the same rule.

Code: `core/photos/core/src/copies.rs` (which photo it is a copy of),
`core/photos/store/src/copies.rs` (the copy, what is shared of it, the write-out),
`app/photos/src/photos_saved.rs`.

A copy whose original is deleted for good becomes a file of its own (`write_out`), without what
its edit cut away or covered:
- The library is read again from storage first, and the original's entry looked for there by name.
  Where anything could not be read, nothing is written out until the next time.
- What was edited meanwhile on another device is what is drawn. Where it changes while the file is
  made, the file is let go of and the copy stays as it was, its pictures too.
- The new file is marked to be freed until an entry names it, so one cut off half way goes with
  the next freeing passes.
- An edit belongs to the file it was drawn on. Two devices that left an entry with different files
  are joined with the file, its size and its edit from the later one. The other file is named in
  the entry (`fileInstead`) until it is seen that the first is stored: then it is freed. If the
  first is not stored any more, the photo is shown from the other.
- A file brought in again while only its edited copy is left gets an entry of its own.

`photos.edit` takes two more: `to` ("library", or "album:<id>", which needs the right to add to
it) and `another`, one more copy of a copy. It answers the copy's `id` and its `edit`.

Built: the copy, its write-out, the picture to share, the save menu for the library and its own
albums, `photos.edit` and the CLI. Not yet: shared albums in that menu, both as one in the
timeline, many photos at once.

## What an edited photo's file carries

A download, an export and what a program is given keep the date, the place, the camera and the
caption (`exif::with_details`). What others are given keeps the date alone, so that a shared
photo never tells where it was taken.

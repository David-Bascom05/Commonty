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
- **On a recipe that is not the photo's own**, a collage's for one: `go("photoEdit", { id, handed:
  { recipe, give, back } })`. `give(recipe)` gets the new one, null for none, at Done and before a
  lock; `back()` goes where it came from. The photo's own edits are neither read nor changed, and
  no draft is kept: whoever hands it keeps what it was given.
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
| `masks` | `{ "v": 1, "list": [{ "shape": {...}, "invert": true, "tools": {...} }, ...] }`: 1 to 16, drawn in their order, each holding the other tools of this table |

A mask's `shape` is one of these. Places are fractions of the photo as taken and upright,
widths are fractions of its longer side, so a crop, a turn or a smaller picture moves nothing.

| `kind` | With |
|---|---|
| `line` | `from` and `to`: whole up to the one, fading to nothing at the other |
| `round` | `at`, `size` (half its width and height), `turn` in degrees, `soft` from 0 to 1 |
| `brush` | `strokes`: each `size`, `soft`, `erase`, and `at`, its places. 20,000 places at most |
| `light` | `from` and `to`, 0 to 1, and `soft`: what the photo as taken has of that light |
| `colour` | `of`, red, green and blue, and `wide` from 0.01 to 1: what is near it in the photo as taken |
| `selection` | `mask`, as `core/photos/select` keeps one. A program names a kept selection with `name` |

A program may write a mask's slider as a number. An inner tool this version does not know makes
the whole edit wrong rather than half drawn, so a tool added to masks is a new version of
`masks`. Masks stay behind when an edit is copied to another photo.

Code: `core/photos/core/src/masks.rs` (what they take), `core/photos/render/src/masks.rs` (where
they are, and drawing them), `app/web/screens/photos/masks.js`.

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

## Adjust: measured

On made-up pictures (`core/photos/render/tests/adjust.rs`), nothing from a camera.

**How long a slider takes**: the whole picture of 2016 x 1512 drawn again, without a graphics
card, on 4 cores of a 2.1 GHz Xeon, a release build. The middle of 25 steps, in two runs;
the same runs differ by up to half, as the computer is shared. Taking the picture to the window is not in it.

| Slider | ms | Slider | ms |
|---|---|---|---|
| Exposure | 5, 7 | Clarity | 9, 10 |
| Contrast | 8, 9 | Dehaze | 7, 7 |
| Highlights | 9, 13 | Curves | 19, 19 |
| Shadows | 9, 14 | Colour mixer | 17, 17 |
| Whites, blacks | 8, 14 | Sharpen | 22, 23 |
| Temperature, tint | 5, 5 | Noise itself | 240, 250 |
| Vibrance | 10, 11 | Any other, with noise set | 4, 5 |
| Saturation | 9, 13 | In a mask: round, painted, by colour | 12 to 21 |
| Auto, the photo read already | 30, 29 | Auto, from the start | 47, 44 |

So 16 ms is not met by curves, the mixer, sharpen, masks that are painted or go by colour, and
several tools at once (up to 56). **Noise misses it by far.** What it works out could be kept
between two steps, at about 280 MB for one photo: too much for a phone. Auto's 100 ms is met.

**How right**

| Asked | Found |
|---|---|
| The fast sums against the exact ones, 1 in CIEDE2000 | for three edits up to the ends of the sliders, under 1 level of 255 at worst |
| A light edge no higher than 2 levels | 1 at most, for 11 pairs of light and dark |
| No steps in a grey ramp | none, each slider at both ends |
| The preview is the export | 800 wide against 2400 made as small, five strong edits: 0.05 to 0.13 on average in CIEDE2000, 99 of 100 pixels within 0.6 to 2.3 |
| The same with masks | 0.03 levels on average, 2 at worst |

**Detail.** Noise of 4 levels, slider at 40: 0.2 are left, and 1.3 of the detail is lost. A blur
that loses as much leaves 3.7. At 100 nothing is left, and 3.8 of the detail is lost. Of 8
levels, 3.7 are left at 40. Sharpen at 100 takes the differences of neighbours from 4.1 to 6.5
levels, and noise of 1 level to 1.4.

**Not as the spec says, or not done**
- Temperature goes from -100 to 100, not in kelvin: a JPEG no longer says what light it had.
- Dehaze takes one amount for the whole photo, so haze that lies only far away goes less well.
- Preview against export has single pixels past 1, where a fine thing is smaller than a pixel.
- No blind comparison with Lightroom, no real photos, no phone, no graphics card.

## On a phone

A phone has a layout of its own: `editorphone.js` and `editorphone.css`; a computer's is
`editordesk.js`, with `photos.css`. `editor.js` has what both share: the recipe, the steps, the
drawing and the saving. A phone is what `kit/handheld.js` says one is: a narrow
screen used by finger. The editor keeps its phone's layout when that is turned on its side
(`phonePages` in `phone.js`). A computer's narrow window keeps the computer's page.

From the top: Cancel, the steps and Save; the photo; the slider of the tool in hand; the tab's
tools as cards; the tabs. On its side the tabs are in the top row and the slider beside the cards.

A tab gives its phone controls with `phone()` beside `tools()` (`tabs.js`). It returns rows: what
the tool in hand has first, the tools to pick from last, each a list of nodes on one line or a
node that lays itself out. `card(button)` puts a button's word under its symbol. Without `phone()`
the tab's `tools()` is shown whole. The tab's phone styles go in the phone's sheet, under `.phone`.

`tests/window/photos-editor-phone.mjs` uses every tool by touch at 412 by 867 and 360 by 740, on a
wide and an upright photo, and the trimmer. After each it checks that the photo is whole, in the
middle, as large as its room and uncovered, and that Cancel and Save can be reached.

Android's web view did not always paint a canvas that the graphics card keeps. So each canvas
a person looks at takes its pen from `pen.js`, which keeps it in memory there.

## A video in the editor

A tab whose line in `tabs.js` says `film: true` takes a video too. The editor then opens one with
such tabs alone, by their buttons in the trimmer. The device draws no look of a video: the tab
gives the picture to show (`ed.shows`), and its `save` makes the new video, which is stored beside
the one it is from. An edit not saved is kept as a photo's is. No tab says so on this branch.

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
albums, `photos.edit` and the CLI, and one photo's edit on many. Not yet: shared albums in that
menu, both as one in the timeline.

## Trimming a video

A video's Edit opens one bar with two ends. What is between them is saved as a new video: a file
and an entry of its own, with the date, place, caption and camera of the one it is cut from, and
hidden where that is. It needs nothing of the other, so either can be deleted.

Nothing is made again. The pictures and sounds go over byte for byte, with a new index:
- It begins at a keyframe, a picture that stands by itself, so the left end goes from one to the
  next. A phone makes one about each second. Pictures that come after the keyframe and are shown
  before it lean on what is cut off, so they stay behind.
- It ends where everything shown by then is in and nothing later. This can be some pictures after
  the place asked for, where pictures are stored in another order than they are shown.
- Nothing of what was cut off is in the file, but for the rest of a sound (about 20 ms) at
  either end. A phone's own tracks of places and movements stay behind.
- Refused in words: a video in pieces (fragmented), a locked one, one whose edit list has more
  than one part or another speed, and one that is no MP4 or MOV.

The file is read in parts of 4 MB at most, never whole where it is over 48 MB, and never written
to the disk unsealed. Where no box answers, the new video is stored on this device and the next
sync sends it.

Code: `core/photos/core/src/trim.rs` (the index read and made anew), `core/photos/store/src/trimmed.rs`
(the file and its entry), `app/photos/src/photos_trim.rs`, `app/web/screens/photos/trim.js`.

`photos.edit { id, trim: { from, to } }` does the same for programs, in seconds, either left out.
It answers the new video's `id` and where it begins and ends, in milliseconds. In the CLI:
`commonty photos edit <id> --trim 2.5-10`.

Checked with videos ffmpeg made, 8 s at 1280 x 720 (H.264 with no pictures out of order, HEVC
with three in a row, both with AAC): every decoded picture of the cut is the very one of the
source, in a row, by its hash. Making the new index took 1 ms. Not checked: a video off a real
phone, one of several GB, slow motion, HDR.

## What an edited photo's file carries

A download, an export and what a program is given keep the date, the place, the camera and the
caption (`exif::with_details`). What others are given keeps the date alone, so that a shared
photo never tells where it was taken.

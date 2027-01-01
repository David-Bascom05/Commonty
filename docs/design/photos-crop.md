# Crop: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Editing

  shape (original, square, 4:5, 4:3, 3:2, 16:9, each on its side too) is held by

## Crop: the spec

Decided with David 2027-01-01, built, but for what stands at its end. What Crop
did before (above) stays; this came to it. The other tabs get a spec of their own as they are decided.

**As built.** Perspective is a tool of the edit (`perspective`, version 1): the two
sliders, the lines, and two numbers that only lines set, the lens and a skew. All of
Crop is one 3 by 3 map between places in what is left and places in the original
(photos-core, frame.rs), so the photo is drawn once, whatever is set. The page has
the same sums (frame.js), and a file of made-up edits that the Rust writes holds the
two together (`core/photos/core/tests/frame.json`).
guides.rs works the numbers out from lines, by the least movement that makes them
straight; lines.rs in photos-render finds lines in the screen's picture, auto.rs asks
which numbers most of them agree on. The page asks the device for both
(`do: "crop"`, photos_crop.rs), by the words a program uses. Not there yet: the lens
is not read from the file, so a photo is taken to be from a 26 mm one until its lines
say otherwise; and the comparison on real photos is not done.

## Built and not yet

|  |  |  |
| --- | --- | --- |
| Agents edit photos (the Photos API) | A program can crop and set exposure (`photos.edit`), nothing else of the editor. | Spec agreed, the rest not built |

# Photos: Crop and Filters as built

What is built of "Crop: the spec" and "Filters: the spec" in [photos.md](photos.md), what
was measured, and what is open.

## Crop

Perspective is a tool of the edit (`perspective`, version 1): the two sliders, the
lines, and two numbers that only lines set, the lens and a skew. All of Crop is one
3 by 3 map between places in what is left and places in the original (photos-core,
frame.rs), so the photo is drawn once, whatever is set. The page has the same sums
(frame.js), and a file of made-up edits that the Rust writes holds the two together
(`core/photos/core/tests/frame.json`).

guides.rs works the numbers out from lines, by the least movement that makes them
straight. lines.rs in photos-render finds lines in the screen's picture, and auto.rs
asks which numbers most of them agree on. The page asks the device for both
(`do: "crop"`, photos_crop.rs), by the words a program uses in `photos.edit`.
4:5 is one of the shapes.

**Measured**, on made-up buildings: four guide lines correct them to within 0.2
degrees, Auto to within 0.5, and a photo without clear lines is left alone.

**Open**

- The lens is not read from the file: a photo is taken to be from a 26 mm one until
  its lines say otherwise.
- The comparison on real photos is not done.

## Filters

Vignette and grain are two tools of the edit (photos-core, over.rs), drawn last
(photos-render, over.rs).

- The vignette gives or takes light by stops, up to three at a corner, round what is
  left of the photo after Crop.
- Grain is worked out from a place on the photo alone. Its grains are a part of the
  photo's longer side, and a picture smaller than the original has the mean of those
  in each pixel. Most is seen in the middle greys, none in black; colours stay.
- `photos.edit` takes `vignette: { amount, size, soft }` and `grain: { amount, size }`,
  the CLI `--vignette`, `--vignette-size`, `--vignette-soft`, `--grain`, `--grain-size`.
  What is not said stays as it is.

**Measured** on a made-up photo of 1600 by 1200, in this session's container: the
vignette is drawn in 0.06 s, both in 0.17 s.

**Open**: the looks, my looks, Match a photo and presets.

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
  its lines say otherwise. The file is read whole for it today, maybe from the boxes, so
  it waits until what is kept of a photo has its lens (`Seen::focal35` is the place).
- On real photos only seven of scikit-image's sample pictures were tried. Turned by 3 and
  5 degrees, the three with clear lines come back by just that; a brick wall, two towers
  and a page come out straight; the other four are left alone. More are wanted.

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

### Looks

A look is a set of Adjust's tools, vignette and grain with a name and a strength from 0 to
200 (photos-core, looks.rs, where the twenty are). An edit keeps the look it has whole, as
the tool `look`, so changing or deleting a saved one changes no photo. It is drawn by the
stages its tools have, after the edit's own. No look is in another: an edit that has one
and is saved as a look becomes one set of tools, and **Open in Adjust** does the same to
the edit. It is offered once Adjust's page has a slider for each tool.

My looks are one record of the library, `photos/looks` (photos-store, looks.rs): 200 at
most, 32 KB each, two devices' changes joined. A name is used once, whatever its capitals.

Match a photo (photos-render, matching.rs) compares how light and how coloured both
photos are from their darkest to their brightest parts, and sets Exposure and a curve each
for red, green and blue, as a look named Match. Where that would take skin out of the
colours of skin, the colour is taken back, then the contrast.

A preset (photos-core, preset.rs) is read by a reader of our own, for the few things XML
needs here. At most 1 MiB, 20,000 tags, 32 deep and 64 points a curve; a document type and
names of its own are refused, so nothing is fetched.

The page asks for all its small pictures as one (`do: "filters"`, photos_filters.rs).

One look goes on many photos from what can be done with selected ones (manylooks.js,
`do: "filters"` with `many`): each is saved as a copy, a few at a time, its own edit kept
under the look, and one Undo puts all those copies in Trash. The CLI takes several ids and
makes an edit of each.

**Programs**: `photos.looks { change? }`, and `look` and `match` in `photos.edit`, by the
permission "Edit photos". A photo matched, or made a look of, is one the program reaches,
never one in Hidden or Trash; the window takes no colours from Hidden either.

**Measured** on made-up pictures in this session's container: 22 small pictures in 0.06 s;
a photo matched to the same one in other light comes within 5 (CIEDE2000) of its average
colours.

**Open**

- The comparison on 50 real photos. Four of scikit-image's sample pictures were looked at
  with every look: skin, fur and an evening sky stay whole.
- Curves of red, green and blue are drawn before Saturation, so a black and white photo
  cannot be toned by them. Sepia keeps a little colour for that, and a preset's toned
  black and white comes in grey.
- Today's nine filters are still drawn for an edit that has one, and are not offered.

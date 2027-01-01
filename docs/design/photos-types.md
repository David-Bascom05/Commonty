# Photos: photo types, as built

What is built of "Photo types: the spec" (photos.md), what was measured and what is
open. The spec is there and not here.

## Light and colour profiles

`core/photos/types`. `open` reads a file as linear light with Rec. 2020's primaries
and white at D65, in floats: 1 is white, nothing is cut off, so a colour outside the
space is below 0 and light brighter than white above 1. It gives the whole photo, a
part, or one averaged to a size in light. `write` is the only place that cuts, and
puts the right profile in: that of the narrowest of sRGB, Display P3, Adobe RGB and
Rec. 2020 that holds the file's colours (`Photo::space`). What is drawn for the grid
and the screen is sRGB, as not every reader of it knows profiles. A file without a
profile is sRGB; a PNG's cICP, gamma and primaries count too.

Open: profiles of inks (CMYK JPEGs), which are shown as before; Adobe RGB said only
in EXIF.

A profile is hostile as well: it and its tables are bounded, and one that makes
white anything but near white, black anything but near black, or a colour far
outside what eyes see, is not used. Tests: `a_profile_that_lies_is_not_used`,
`a_picture_too_large_is_refused_before_it_is_read`, and files and profiles damaged
at random (`tests/fuzz.rs`).

# Photo types: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Photo types: the spec

Decided with David 2027-01-01, being built: every common type of photo is shown at
its full size, edited and exported, not only kept. Built so far: colour profiles
and RAW (below).

**Light and colour profiles** (`core/photos/types`, built). `open` reads a file
as linear light with Rec. 2020's primaries and white at D65, in floats: 1 is white,
nothing is cut off, so a colour outside the space is below 0 and light brighter than
white above 1. It gives the whole photo, a part, or one averaged to a size in light.
`write` is the only place that cuts, and puts the right profile in: that of the
narrowest of sRGB, Display P3, Adobe RGB and Rec. 2020 that holds the file's colours
(`Photo::space`). What is drawn for the grid and the screen is sRGB, as not every
reader of it knows profiles. A file without a profile is sRGB; a PNG's cICP, gamma
and primaries count too. Not read yet: profiles of inks (CMYK JPEGs); they are
shown as before.

A profile is hostile as well: it and its tables are bounded, and one that makes
white anything but near white, black anything but near black, or a colour far
outside what eyes see, is not used. Tests: `a_profile_that_lies_is_not_used`,
`a_picture_too_large_is_refused_before_it_is_read`, and files and profiles damaged
at random (`tests/fuzz.rs`).

**RAW** (`core/photos/types/src/raw.rs`, built; not joined to the editor yet). `open`
develops a raw file into the same light: the camera's white balance, its colours by
the matrices in the file or rawler's list of cameras, the lens corrections a DNG
asks for. Where a colour was too bright for the sensor it is taken from those that
were not, so a white sky is not pink. The photo is made as bright as the camera's own
picture of it, but pushes no more than one pixel in a hundred past white. No curve,
sharpening or noise reduction: those are the editor's. `open_or_inside` gives the
camera's picture where the raw data can't be developed, and says why: a camera or a
way of packing that isn't known, or colours nobody has measured.

Tests: `a_camera_not_known_shows_the_picture_inside`,
`a_raw_file_past_the_limit_is_not_developed`,
`a_maker_whose_reader_trusts_the_size_is_refused_as_well`, and raw files damaged at
random. rawler sets memory aside for the size a file names, and memory that is not
there ends the whole app, so every size in the file is asked before rawler sees it.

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

## RAW

`core/photos/types/src/raw.rs`; not joined to the editor yet. `open`
develops a raw file into the same light: the camera's white balance, its colours by
the matrices in the file or rawler's list of cameras, the lens corrections a DNG
asks for. Where a colour was too bright for the sensor it is taken from those that
were not, so a white sky is not pink. The photo is made as bright as the camera's own
picture of it, but pushes no more than one pixel in a hundred past white. No curve,
sharpening or noise reduction: those are the editor's. `open_or_inside` gives the
camera's picture where the raw data can't be developed, and says why: a camera or a
way of packing that isn't known, or colours nobody has measured.

Tests: `a_camera_not_known_shows_the_picture_inside`,
`a_raw_file_past_the_limit_is_not_developed`,
`a_maker_whose_reader_trusts_the_size_is_refused_as_well`, and raw files damaged at
random. rawler sets memory aside for the size a file names, and memory that is not
there ends the whole app, so every size in the file is asked before rawler sees it.

rawler and not LibRaw: both read the cameras tried here; rawler is Rust, so that a
hostile file is an error, where LibRaw's 0.22.1 of April 2026 mended seven overflows
a photo could reach. Not read: Nikon's High Efficiency files.

Measured with a photo from each of 12 cameras, on 4 busy cores: 1 to 4 s and 0.3 to
1 GB for 12 to 36 million pixels; 8 s with the lens corrections of a DJI DNG, 13 s
for a DNG of 45 million pixels packed as JPEG XL, 21 s for a Fujifilm X-T3, whose
sensor takes the longest to work out.

Open: a developed photo has less contrast than the camera's picture, as it has no
curve; a limit on time and memory by the system, as it runs in the app itself.

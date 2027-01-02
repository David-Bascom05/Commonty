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
sharpening or noise reduction here (the look: "A raw file's look"). `open_or_inside` gives the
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

Open: a limit on time and memory by the system, as it runs in the app itself.

## TIFF

`core/photos/types/src/tiff.rs`, by the tiff crate. The first picture of a file: 1
to 16 bits or floats, LZW, deflate, PackBits, fax or JPEG, strips or tiles, colours
together or a plane each, by a palette, in YCbCr or in inks, and the newer kind for
large files. Floats without a profile are light, and keep what is brighter than
white. `write` makes one of 16 bits a colour with its profile, deflated.

A camera's raw file is a TIFF too. `raw::plain_tiff` tells them apart by the first
directory: a raw file's is a small preview, or names a sensor's packing or colours;
when in doubt it is a raw file. The files of the 12 cameras tried all stay raw.

A TIFF past 48 MB, as most of 16 bits are, is read whole for its tile up to 512 MB.

Open: the colours CIELab; inks by their profile (they are turned into colours the
plain way); pages after the first.

## JPEG XL

`core/photos/types/src/jxl.rs`, by jxl-oxide. It is read in its own colours, HDR
too (PQ and HLG, white at 203 candela). A photo packed with loss is stored as light
by eye (XYB), and the library cuts that to sRGB on its way to any wider space, so
its XYB is taken as it is and turned into light here; the tests hold it to the
colours libjxl was given. A file can lay many pictures on one another before the
first is shown, which is time without size, so those are counted.

Open: writing one; its HDR when the file is plain light.

Tests for both: `tests/more.rs`, with files of libtiff and libjxl;
`a_size_past_the_limit_is_refused_before_it_is_read`,
`many_layers_are_work_and_have_a_limit`, `damaged_tiffs`, `damaged_jpeg_xls`.

## AVIF

The boxes are read by `core/photos/types/src/heif.rs`, which is ours and is for HEIC
as well: which picture is the photo, its tiles, its see-through part, its crop, turn
and mirror, its profile or colour numbers. `av1.rs` decodes a picture by
heifer-av1-dec, and `avif.rs` turns brightness and colour into the file's own red,
green and blue: 8, 10 and 12 bits, colours at full, half or quarter size, grey, PQ
and HLG.

Decoders weighed, 2027-01-01, on 115 pictures made by libavif (every chroma, 8 to 12
bits, film grain, screens, without loss, in steps):

| | rav1d 1.1.0 | heifer-av1-dec 1.11.0 |
|---|---|---|
| Is | dav1d in Rust, called as a C library | written from AV1's text in Rust |
| Licence | BSD-2 | MIT or Apache-2.0 |
| Unsafe code | 481 lines | none, and forbidden |
| Other crates | 28 | none |
| The same pictures | yes | yes, to the last bit |
| Time for all, one thread | 1.64 s | 1.53 s |
| A damaged file | ends the whole program within seconds of trying: a panic cannot pass a C function | 298,000 tried, no panic |

heifer-av1-dec it is. It is young (since November 2026, by one person), so its version is fixed until the next was looked
at, and it is behind one function. rav1d-safe, zenavif and others are AGPL-only or sold.

`write` makes an AVIF of 10 bits with a colour for every four pixels, which every
reader of AVIF takes, with the profile in it; the boxes are ours (`avif_write.rs`), the
coding heifer-av1-enc's. On a photo of 1.5 million pixels and at the same size it is as good as
rav1e 0.8.1 at speed 9 in about the same time; rav1e at speed 6 is half a dB better and
takes 2.5 times as long. 10.7 million pixels take 4.7 s on a busy computer of four
cores. Chromium, libavif and libheif read what it writes.

A photo is at most 8 frames, tiles are all as large as the first and none lies outside
its picture, and no size past the limit on pixels is decoded.

Tests: `tests/more.rs` with libavif's files; `tiles_are_as_large_as_their_picture`,
`a_film_is_not_a_photo`, `a_picture_larger_than_it_may_be_is_refused`, `damaged_avifs`.
Open: films (.avis) show their first picture or nothing; no HDR AVIF is written.

## HEIC

Its pictures are HEVC, which is under patents: a pool, Access Advance, which took over
Via LA's in December 2025, and owners outside it ask for money for each copy of a
program that decodes it, free programs as well. The last patents end between 2033 and
2041, by what others write; no list was checked. So the app carries no HEVC decoder,
neither C nor Rust (libde265 and the Rust ones would be a copy of ours to pay for), and
none is downloaded for the person. `core/photos/types/src/system/` asks the system's:

| System | Decoder | What is needed |
|---|---|---|
| macOS, iOS | ImageIO | nothing |
| Windows | WIC | the HEIF and HEVC extensions of Microsoft's store; the second may cost a dollar |
| Android | AImageDecoder | Android 11. On 9 and 10 HEIC is not read |
| Linux | the ffmpeg the person has, in its sandbox | any ffmpeg with HEVC in it, as Debian's and Ubuntu's |

On a Windows without them an open HEIC photo says "Needs Microsoft's HEVC extension", in
its place where it has no picture and in its details. Pressed, it opens the extension's
page in Microsoft's Store, and in the browser where the Store does not open
(`HEVC_STORE`; the window names no address). Whether it is lacking is found by reading a
small HEIC of ours (`needs_hevc`), so that a damaged photo never says it. Photos that
came without a picture get one once the extension is there: till then none of them is
noted as tried (`photos_mend.rs`).

Linux, what else is possible: the decoder in the graphics chip (VA-API), for which the
chip's maker has or has not paid, and which many systems leave out; GNOME's own loaders
(glycin), which load libheif where a distribution has it. Either could come behind the
same function. Fedora's and the Freedesktop runtime's ffmpeg leave HEVC out: there a
HEIC stays without a picture, kept and named as what it is.

Systems differ in whether they turn, mirror and crop by themselves, and whether they
listen to EXIF as well. So each gets a copy of the file that says none of it (`plain` in
heic.rs), and turn, mirror, crop and colours are read from the boxes by us, the same as
for AVIF. ffmpeg gets the HEVC alone, all tiles in one stream: it need not know HEIC,
which it does only since 7.1. A photo so read is a photo like any other: its grid and
screen pictures, zoom and edits are made from it at its full size.

The system's decoders are not memory-safe. On Linux ffmpeg is in the sandbox. Android
decodes HEVC in a process of its own, and so, as a rule, does macOS; on Windows it runs
in the app, with what Microsoft keeps safe. What is checked here: the size before the
system is asked, and after; 60 seconds and 256 MB of stream for ffmpeg.

Tests: in `heic.rs` and `system/linux.rs`, with files of libheif.
Open: Windows, macOS and Android are compiled, and were not run. See-through parts are
not read on Linux and Windows.

## In the editor

`core/photos/render/src/taken.rs` opens an edit's original for the stages (#2451): its
light as it is in the file, a raw file's developed. A photo whose numbers are a
screen's (sRGB, 8 bits) goes in as it did, pixel for pixel, and so does every photo
without a tool set.

The editor draws on the screen's picture, which is sRGB with 8 bits. For the kinds that
hold more (raw files, TIFF, JPEG XL, AVIF, HEIC) it draws on the original instead, made as
small as the screen's picture (`app/photos/src/photos_types.rs`), and the eyedropper
reads the same. So what is seen is what is exported. Where the original is not to be
had it draws on the screen's picture, and the export may differ.

Open: a JPEG in Display P3 is edited on the screen's picture, whose colours are cut to
sRGB, as its export's are at the end: they differ where an edit brings such a colour
back. A raw file without a tool set is exported as its camera's picture, so the first
tool changes its look. The first tool on a Fujifilm raw file waits 21 s. An edit holds
the photo's light twice, 24 bytes a pixel.

## Ultra HDR

A phone's JPEG can hold a second, small picture that says how many times brighter each
place is on a screen that can show it. `core/photos/types/src/gain.rs` reads it in the two
forms there are, Google's XMP and ISO 21496-1, and writes both; no library. It is found
by where the first JPEG ends, as programs that change a file often leave the written
places wrong.

**Through an edit** (`core/photos/render/src/hdr.rs`): the edit is drawn twice at the
small picture's size, on the photo and on the photo with its brighter part, and what
then differs is the edited photo's. So it follows every tool, also those made later, and
none has to know of it. Framing, blurs and marks go through the code the photo itself
goes through. A tool makes the photo darker or lighter; how much brighter than the
white beside it a lamp is stays as it was, where the tool leaves it.

| Threat | Test |
|---|---|
| A face blurred in the photo is seen in the small picture | `what_is_hidden_is_hidden_in_it_too` |
| A second picture that says it is gigabytes | `a_second_picture_too_large_is_not_decoded` |
| Numbers that are none or past any screen | `numbers_in_lists_and_elements_are_read`, `damaged_gains` |

Checked with libultrahdr 1.4.0, both ways, on a photo of 12 million pixels: it reads
what is written here, whole, cropped and turned, and with Exposure. Finding and reading
the small picture takes 0.04 s; the whole export 0.8 s, 1.4 s with a tool (not built for
speed).

A JPEG keeps it. A copy as PNG, TIFF or AVIF does not yet. A file whose
first picture is the HDR one is not read for it.

**An iPhone's own form** is read too (`apple.rs`): a grey picture beside the photo, in a
HEIC or after a JPEG, and two numbers in the maker's note that say how bright its white is,
by the formula in Apple's article "Applying Apple HDR effect to your photos". The system
decodes that picture as it does the photo. What is written of it is Ultra HDR. Its tests
have a file made by hand, whose second picture libheif finds too; no file of a real iPhone
was read.

## Another type and size

`copy` in `core/photos/render/src/copy.rs` writes a photo, with its edit or without, as
JPEG, PNG, TIFF (16 bits) or AVIF, its longer side no more than asked. Programs ask by
`photos.get { what, format, size }`, the command by `--format` and `--size`;
`photos.export` gives the ids, and each is fetched so.

- `what: "developed"` is a camera's raw file from its sensor's data; `original` with a
  format is the picture its camera put inside. A camera that is not read yet is an
  error in words. Without a format, `developed` is a JPEG.
- The copy has the narrowest profile that holds the photo's colours. Its tools, turns,
  straightening and crop are drawn in light, so a TIFF has all its steps. The older
  adjustments, filters and marks are drawn in a screen's 8 bits of sRGB, and a copy
  with one of these holds no more, whatever its type.
- A JPEG keeps the HDR part.
- A JPEG says when the photo was taken. PNG, TIFF and AVIF do not yet, and none says
  where: who passes a copy on does not pass on a place without knowing.

- HEIC is written on macOS and iOS, by ImageIO, with the same profile (`system/apple.rs`).
  Elsewhere asking for it is an error that names AVIF. Linux has no encoder that needs no
  licence (HEIC, above); Android's own is for Java alone; Windows has one only with
  Microsoft's HEVC extension on some computers, which is not built.

## HDR on a screen

Only the open photo is drawn brighter than the page. The picture a window is given for
it, whole (`fit`) or as the pieces of a zoom (`Deep::piece`), is a JPEG with the photo's
gain map beside it (`gain.rs`); an engine that does not know it draws the plain one. The
grid's tiles have none. So nothing in the page asks what a screen can, and there is one
picture, not two.

- A JPEG's own gain map is used. HEIC, AVIF, JPEG XL, PNG and TIFF whose light goes past
  white (PQ, HLG, linear) get one made of it (`Gain::of`).
- An edited photo has its edit's (`hdr::through`), and what hides something hides it there.
- A whole picture made smaller carries the map as it is: in the measurement it cost
  no more than the differences between runs.
- A photo added before this has its plain picture until its pictures are made again; its
  zoom has the HDR part at once.
- Not yet: a gain map of ISO 21496-1 inside a HEIC or AVIF (`tmap`).
- A gain map with a colour of its own for each place is read in the photo's space and
  laid on a picture in sRGB, which shifts a strong colour a little.

What each web view does with it. "Said" is its maker's own text, "seen" is tried here,
and "open" is neither:

| Web view | HDR in an `<img>` | |
|---|---|---|
| WebKitGTK (Linux) | no | WebKit turns HDR display on for macOS 26, iOS and visionOS alone (`PlatformEnableCocoa.h`; `PlatformEnableGlib.h` names none). It draws the plain picture |
| WKWebView (macOS, iOS) | from 26 | said for Safari 26 on both; that the same holds in an app's web view is open |
| WebView2 (Windows) | open | its engine is Chromium. Here Chromium 159 knows `dynamic-range-limit` and decodes the file; brighter than white can't be seen without an HDR screen |
| Android's WebView | open, and not as it is | Android 14 shows HDR only in a window whose colour mode is `COLOR_MODE_HDR`, which the app does not set |

Sources: [WebKit's flags](https://github.com/WebKit/WebKit/tree/main/Source/WTF/wtf),
[Safari 26.0](https://webkit.org/blog/17333/webkit-features-in-safari-26-0/),
[Android](https://developer.android.com/media/grow/ultra-hdr/display).

Left: the switch in Photos' settings (`dynamic-range-limit: standard` on the open photo
where it is off), Android's colour mode while such a photo is open, and a look at each on
a real HDR screen.

## A raw file's look

The edit's tool `raw` is `camera` or `plain` (`core/photos/core/src/developed.rs`), and
`core/photos/render/src/raw_look.rs` draws it, before the rest of light and colour. In
Adjust it is the switch "Camera look", which is on; for a program it is `raw` of
`photos.edit`, and `commonty photos edit <id> --raw plain`.

`camera` is one curve, y = (1 + k / w^1.5) x^1.5 / (x^1.5 + k), flatter towards both ends.
Middle grey stays where it is, before the photo is made as light as the camera's own
picture in its middle and brighter part. w is the brightest there is in the photo, which
comes out as white, so nothing larger than a point is cut off. Hue is kept. `plain` is the
light as it was developed.

An edit keeps the look it was saved with: one that says none was saved before there was
a look, and stays plain. Every new one says its look. A raw file whose edit is taken off
has the camera's look again. The pictures kept of it are made for the look its edit has.

Measured on the 12 cameras' files (Canon 2, Nikon, Sony, Fujifilm, Olympus, Panasonic,
Pentax, Leica, Samsung, DJI, and one DNG) against the JPEG in each, in CIE's lightness of
0 to 100, over 99 parts of the photo from its darkest to its brightest:

| | plain | camera look | the camera's JPEG |
|---|---|---|---|
| away from the JPEG, on average | 6.1 | 1.9 | |
| the worst file | 14.1 (Sony) | 5.0 (the DNG) | |
| from the darkest tenth to the brightest (contrast) | 47.9 | 53.8 | 57.7 |
| pixels past white, on average and at most | 2.2%, 5.8% | 0.004%, 0.02% | |

An exponent of 1.6 was a little nearer still (1.6 against 1.8 in the trial); 1.5 leaves
more for the editor. It takes 0.05 to 0.12 s on a picture of 2560 wide. The colours are
less strong than some cameras make them, most of all in that DNG. With this look a
developed photo has no part brighter than white, and so nothing for an HDR screen; the
plain one has.

## Which picture a raw file shows

Until it has an edit, its camera's own picture, and the details say "Camera's picture".
Saving the first edit, in the editor or by `photos.edit`, stores the pictures of it
developed (`to_develop` in `photos_types.rs`, `core/photos/store/src/developed.rs`): from
then on grid, viewer, zoom, editor and export are of one picture, and the details say
"Developed". The camera's stays in the file, and its stored pictures beside the new ones,
which have names of their own, because devices keep a larger picture by its name for good.
In the window too it has another address (`.0` after its id), as each edit has.
Taking the edit off does not change it back.

- The editor's photo is what they are made from, so a save waits for no second developing.
  A program's first edit develops the file, which takes as long as opening it in the editor.
- With the boxes out of reach the edit is saved and drawn on the pictures it has (the
  camera's, or those of the other look), and the next save asks again.
- A raw file that is not read here keeps its camera's picture, and the details say that it
  can't be edited yet. The editor's tools work on the camera's picture then, and so does
  the export.
- Whether it can be read is found by reading the sensor's data (`can_develop`), not by a
  list of cameras, when the details are looked at.
- An automatic tool a program asks for with a raw file's first edit still measures the
  camera's picture.

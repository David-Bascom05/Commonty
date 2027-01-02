# Photos: collages as built

The spec is in [photos.md](photos.md), "Collages: the spec". This is what of it is there,
what was measured, and what is left.

## The core

`core/photos/collage` holds what a collage is, arranges it, and draws its pages.
`core/photos/pieces` holds text and stickers, for
collages and Markup alike.

- **A collage** is pages with areas, and in them tiles: each names a photo of the library
  and which part of it shows. An area is a tree of lines, so dragging one never leaves a
  hole. Sizes are of the page's shorter side, so a page is the same at any size.
- **Arranging** cuts the page in two again and again, and changes the cuts for the better
  a few thousand times. It counts what is cut off each photo, how large the better ones
  are, and which colours meet. It may not cut a face it is told of; finding faces is not
  its work. What the person placed is not moved.
- **Templates** are `templates.json`, made by `templates.py`: areas, text, stickers and a
  background, for a wide, a square and a tall page.
- **Stickers** of the sets are shapes in `stickers.json`, drawn for Commonty.
- **A page comes out** as a picture or PDF from the same drawing. A printed page has 300
  dots to the inch, and its bleed.
- What a later version adds to a collage, a page or a piece is kept when this one saves it.

Its threats, each with a test: a template is read with an exact list of fields, so a link
or code in one is refused; a picture taken as a sticker is checked for its size before it
is read; a collage with numbers out of range is refused and not drawn.

## Kept, and seen in the library

`core/photos/store/src/library/collages.rs` is the one place that reads and writes them.

- **The collage** is a record of its own. Two devices' or people's changes to one are
  joined photo by photo and piece by piece, so neither is lost.
- **Its picture** is a photo like any other, whose entry says which collage it is of. The
  timeline, albums and sharing have that picture and nothing else. A new picture takes the
  place of the last one: its albums, caption, heart and place as a cover go with it.
- **A photo that leaves Trash for good** leaves its picture in the collages that have it
  (`collages/leaving.rs`). The record says so before the photo goes.

What could go wrong, and the test for it (`core/photos/store/tests/collages.rs`):

- A collage shows a Hidden photo: one with a Hidden photo is Hidden, also when the photo is
  hidden later or has left Trash. It cannot be shown again while the photo is Hidden.
- Who is given a collage is given its photos: the picture and its entry name none of them.
- A photo goes and a collage loses it: it stays in Trash while any collage cannot be read,
  or its picture cannot be kept.
- A photo covered in Markup comes back bare: the picture kept is drawn with the photo's
  edit, also where the collage has an older one.
- A Hidden photo leaves a picture where it can be seen: it waits until the collage is
  Hidden, and its picture is kept apart.
- A photo is hidden, covered or put in Trash on another device while Trash is emptied: one
  whose entry is not the one its picture was kept of waits for the next pass.

## Programs and the command line

`app/photos/src/photos_collage_agent.rs` answers `photos.collages`, `photos.collage` and
`photos.stickers` (agent.md). Every part of a collage can be set: a program reads one whole,
changes it, and gives it back.

- A program reaches a collage only if it reaches every photo in it, and never one that is
  Hidden or in Trash. It makes and changes them only with "Read and add".
- A collage a program gives back can only have photos it reaches, or that were in it. A
  picture kept of a photo that is gone, or the person's own sticker, cannot be named to
  get at it.
- A collage saved as a file counts as so many originals as it has photos.

## The screens

`app/web/screens/photos/collage/`: the page over the window, tabs above, one strip of
tools under it. `pieces.js` has the tools for text and stickers, made for Markup too.
Where each photo is, is worked out in the window so that a drag needs no answer from the
device; `core/photos/collage/tests/cells.json` holds both sums to the same places.

A collage starts from nothing, from selected photos (`collage/start.js`, through the
list of `acts.js`), or from an album: of a large one, 30 photos, its favourites first and
the rest from all through it. Photos hidden many at once take their collages with them,
and one Undo shows all again.

## Collages that move

`app/photos/src/photos_collage_film.rs` makes the video; `core/storage/ffmpeg` reads the
videos (`clip.rs`) and writes the new one (`film.rs`), both contained as for every
picture of a video.

- Videos play in their places, and motion photos whose film stands in their own file (as
  Pixels and Samsungs keep it). An iPhone's picture and its film are two files still;
  those play once Photos joins them.
- Each picture of it is the page drawn whole, by the code that draws the JPEG, so text,
  stickers, frames and a photo's own edit are in every one.
- A page lasts as long as its longest video, from 4 to 30 seconds, and shorter ones begin
  again. Pages come one after another. At most 12 play on a page, the largest; the rest
  stand still. It is 1080 on its shorter side and 1920 at most on its longer, 30
  pictures a second.
- "Play" shows a page of it in half the size over the stage. "Save as" has "Video" and
  "Video with music", a file the person picks. The sound of the videos is not in it.
- For programs, `as: "mp4"` in `photos.collages`; `commonty photos collage --save x.mp4`.
  Without music: a program names no file of the person's to read.
- Made on a computer with ffmpeg and a sandbox for it, as a video's own picture is; the
  buttons are not there elsewhere, phones among them.

Threats, each with a test (`e2e_collage_film.rs`, `clip.rs`, `film.rs`):

- A cover or blur hides one place in a still while a film moves under it: a photo with one,
  in the collage or set on the photo since, stands still, as does one whose edit can't be read.
- A photo that is Hidden or gone is in no video; asked again when it is done.
- A file that says it is a video and names other files or addresses gets nothing.

## One collage made together

In a shared album, "Collages" has those its people make there. Who may add photos may
make and change them; who may look sees them and saves them as a file.

- **Nothing is written over** (`core/photos/collage/src/together.rs`). Each person has a
  book of a collage: for every part of it, who set it last, when, and to what. Each writes
  their own alone (`core/photos/store/src/album_collages.rs`), and a collage is all the books
  together. They can be put together in any order, any number of times, with the same answer.
- **Of a part two people set, the later is shown.** What one takes away goes, unless another
  changed it since and the first had not seen that: then it stays.
- While a collage is open, what others do comes in every five seconds, and with every save.
  Undo takes back what was done here and leaves what others did.
- Its photos are the album's, read as the album reads them. The person's own stickers go
  into the album with it. It is not in anyone's library; "Save as" makes a file.
- Two who save in the same moment: the users service takes one, and the other is put
  together with it and saved again.

Threats, each with a test (`tests/together.rs`, `album_collages.rs`, `e2e_together.rs`):

- A member writes another's book: it is not read, as its author is not the one in its name.
- A clock set far ahead would win for ever: what is dated past tomorrow is not read.
- A part that is no such part is left out, and the rest stays.
- A photo that is not in the album is in no collage of it, and one taken out is out of them.
- A sticker is only the picture its name says.

Left here: videos stand still in one made together; programs reach no shared album yet
(photos.md), so none of these either.

Each photo in a collage can be moved, turned, mirrored, filtered and framed there. "Edit
photo" opens the photo editor on the edit it has in the collage; what is done there is the
collage's, and the photo itself stays as it is. The button is there where the editor takes an
edit handed to it (`photoEdit.handed`), not in a collage made together, whose photos are the
album's, and not for a picture kept of a photo that is gone.

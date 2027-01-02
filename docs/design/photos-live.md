# Live Photos and motion photos

What is built of "Live Photos and motion photos: the spec" (photos.md), and how.

## Finding what belongs together

`core/photos/core/src/live.rs`, pure functions on a file's bytes:

- `picture_mark`, `film_mark`: the mark Apple puts in both files. In the picture it is in Apple's
  own notes in Exif (tag 0x11), in the film under `com.apple.quicktime.content.identifier`.
- `film_in`: the film inside a picture. Google's form (XMP says its length, and it is the file's
  end; the older MicroVideo too), Samsung's (a list of parts at the file's end) and HEIC's
  `mpvd` box. It counts only where a film is really there.
- `belongs`: which of the pictures with a film's mark is its own. They were taken in the same
  moment; the one with the film's name goes first, and one as it was taken before one that was
  edited. Apple copies the mark into edited and shared copies, so the mark alone joins nothing.

What can't be read is no mark and no film, and the picture stays as it was.

## Joining

`Photos::commit` (core/photos/store/src/library.rs) is where every way in ends: phone backup,
each import, adding by hand. It joins what just came with what is there (`Library::moments`),
so whichever of the two files comes last makes them one. Nobody has to call anything.

- They stay two entries, and the film's has the link `with` to its picture (facts.rs). So both
  originals are kept as they came, and a version that doesn't know the link shows two.
- A film hidden or in Trash by itself is left there. A picture has one film.
- Those of an earlier version are joined in the background after an unlock (photos_mend.rs),
  last of all; a phone does it only while it charges and nothing counts what it loads.
  Each short film is asked for its mark, then only the pictures one may belong to, and those
  named as the ones with a film inside are (`PXL_….MP.jpg`, `MVIMG_…`). Reading every picture
  would fetch the whole library from a box. So a Samsung's picture that was in the library
  before is not found: nothing but its file says that it has a film.

## Playing

`app/web/screens/photos/moment.js`. The page asks for the film of a picture at the picture's own
address (`/m/<id>`), and `Photos::film_range` gives it from the film beside it or out of the
picture's file, its index moved first so that it plays from its first bytes.

- In the grid under the mouse; a finger held there selects. The open photo plays while it is
  held, and with Play. Sound is a button of its own, off each time the app starts.
- By itself only while the switch `live` is on, and not where the system asks for less motion.
- **A picture shown with edits does not play.** The film would show what a cover hides or a crop
  left out. `film_range` refuses it, so no address gives it, until edits hold for the film too.
- A film that can't be played is taken away, and the picture stays as it was.

## Saving a part

`core/photos/core/src/live_out.rs` takes a part out of a file and encodes nothing anew.

- `still`: the picture with no film in it. In a JPEG the film is cut off and the words that
  say there is one are written over; in a HEIC its box becomes an empty one of the same size.
- `silent`: the film with its sound's bytes written over and its track made an empty box. The
  file stays as long as it was, so nothing else in it moves.
- Each looks at its result again. Where it isn't sure that the part is gone, there is no file, and
  that is said.

`app/photos/src/photos_live.rs` gives them to Save as in the open photo, and to programs:
`photos.get` with `still`, `film` or `quiet`. Several photos downloaded at once take both files of
an iPhone's, but never the film of one shown with edits.

## How it plays

`core/photos/core/src/motion.rs`, the tool `motion` of the photo's edit: `effect` (`loop` or
`bounce`), `trim` (its first and last moment in milliseconds) and `sound`. They are settings:
the picture and the film stay as they were taken, and a photo with nothing else in its edit is
still saved as its original.

- Set in **Film** (`app/web/screens/photos/film.js`), by `photos.edit { motion }`, and by
  `commonty photos edit <id> --effect bounce --trim 0.5-2 --sound off`.
- The way back is drawn from pictures kept while it played forwards, for no window plays a film
  backwards: at most 90, and 960 points wide.
- **A GIF** is drawn by the page, which has the decoder, 12 pictures a second and 480 points
  wide, and made by `core/photos/render/src/gif.rs`. So a program can't ask for one.
- A trimmed film is not saved as a film: what was cut off would still be in the file. As a GIF
  it is.
- `motion::shows` says whether a film may be seen with an edit: only where the edit changes
  nothing of the picture, and holds nothing this version doesn't know.

## Another moment

**Another moment** in the open photo (`film.js`): a moment of the film, or all of it in one
picture with what moves drawn out. The page draws it in the film's whole size and says when
that is smaller than the photo. It is kept as a photo of its own beside this one
(`photos_live::moment`): same time and place, named after it, `copyOf` it. The photo stays as it
is. It does not take the photo's place in the grid.

**Open:** another moment in the photo's own place, saving a trimmed film, edits that hold for the film, the choice where photos are shared,
shared albums, collages and the TV.

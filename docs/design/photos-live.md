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
- Those of an earlier version are joined in the background after an unlock (photos_mend.rs).
  Each short film is asked for its mark, then only the pictures one may belong to, and those
  named as the ones with a film inside are (`PXL_….MP.jpg`, `MVIMG_…`). Reading every picture
  would fetch the whole library from a box. So a Samsung's picture that was in the library
  before is not found: nothing but its file says that it has a film.

**Open:** playing, another moment as the photo, effects, saving and sharing.

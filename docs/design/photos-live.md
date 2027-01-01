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

**Open:** joining as they come in, those already in the library, playing, another moment as the
photo, effects, saving and sharing.

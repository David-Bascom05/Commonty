# A phone's shots

What is built of "Pixel phones" in the spec of the photo types (photos.md). The HDR part
of a phone's JPEG is in photos-types.md.

- **The date in the name** (`pixel::taken`): `PXL_20240518_143012123...` is in UTC, as
  Google's camera writes it. Used where the file itself says no date, before the date the
  file was last changed.
- **The film of a motion photo** (`pixel::film`): an MP4 after the picture, its length in
  the picture's XMP, in the form of 2017 (`MicroVideoOffset`) or the one after it. Only
  what reads as a film is one. The entry is `MotionPhoto`, its length the film's. "Play the
  moment" in the viewer plays it in the photo's place, and the photo is back at its end.
  The file stays whole: the film is read out of it while it plays, and held in memory for
  the one photo. A HEIC's film is not read, nor one in a file too large to hold.
- **One shot, one tile** (`pixel::shots`): a RAW, and what a portrait or night picture was
  made from (`ORIGINAL`), go with the photo of their shot as a part (`facts.rs`, `As::Shot`).
  They are hidden, in Trash and back with it. By the name up to its first dot, the same two
  seconds and the same camera, and only where exactly one photo leads. One that is in an
  album, favourite, named or edited stays on its own. Found when files are added and after
  an unlock; both files stay as they came. "Same shot" in the details leads from one to the
  other.

| Threat | Test |
|---|---|
| A film's length that is none, or past the file | `the_film_after_the_picture_is_found_and_nothing_else_is` |
| The film of a hidden photo played once more, with Hidden closed or the device locked | `a_shots_film_plays_and_its_raw_is_one_tile_with_it` |
| Two photos that only share a name become one tile, and one is lost from sight | `what_is_of_one_shot_goes_with_the_photo_that_shows_it` |

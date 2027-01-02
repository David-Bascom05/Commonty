# Photos: import, and later facts

What is built. What Photos is to be is in photos.md.

## Google's export

Takeout gives a library as up to hundreds of .zip or .tgz parts, a photo and
the JSON with its date, place and words often in different ones
(`core/photos/import`: `packed.rs` reads the parts, `export.rs` plans).

- The parts are read where they are; nothing is unpacked to the disk. A .zip's
  files are found by its list. A .tgz is one stream: it is gone through once,
  and the decompressor's state kept every 64 MB, so that a file is reached
  again from the nearest mark before it.
- All parts are looked through before anything is stored. A missing part is
  named from the numbers of the others, one cut off or damaged too, and the
  rest comes in. Of a .zip damaged in the middle, only the files hit are
  refused (each has its checksum); a damaged .tgz gives nothing, as nothing
  says which of its files are whole.
- Names: shortened ones, numbered ones, ".supplemental-metadata" cut at any
  letter, "-edited" and the years' folders in Google's languages. A year's
  folder in a language not known here is told from an album by there being
  several of one name but for the year. An album's folder may hold a photo's
  JSON alone: its file is the one of that title and second elsewhere.
- One photo is one entry. The same bytes in a year's folder and in albums are
  one photo in those albums, settled before anything is stored. Its id is made
  of its bytes and a key of the library's: imported again, after a stop, or on
  two devices, it is the same entry. Bytes the library has from elsewhere get
  no second entry either; that photo joins the albums, and learns what it does
  not say itself. Nothing stored is merged, replaced or taken away.
- A Live or motion photo's video (up to 10 seconds) is an entry of its own,
  linked to its picture (Facts): it shows, hides and goes to Trash with it.
- Google's trash is left out unless asked for, and then goes to Trash; photos
  a partner shared come unless left out; the archive,
  favourites and names of people are kept as facts.
- A copy Google edited comes in as a photo of its own and says which one it was
  made from (Facts, copyOf), as a copy saved here does; also where either of the
  two came first.
- What Google had locked comes in hidden, and is named in no album: by its
  folder's name, whatever details that folder has, or by its own details,
  wherever it lies. Details found only later hide it then, if this export
  brought it in and nobody has changed it since (Facts, import); one a person
  had already, or shows themselves, stays so, and the page counts them.
- Time zones: Google's times are in UTC. The file's own clock beside it says
  how far off it was; else the photo nearest in time, within a day; else this
  computer's zone at that time.
- The page says how many files the export held and where each went: in, here
  already, a copy, left out, or not read, by name. The numbers add up to the
  first, until the next import. Try again
  reads the same parts, those added to their folder since too, and takes
  only what is not in yet or is known better now: what a person put in Trash
  or changed meanwhile stays so. A part whose disk is away is waited for.

Threats, each with its test (`app/photos` `e2e_takeout.rs`, `core/photos/import`):

| Threat | Met by | Test |
| --- | --- | --- |
| A damaged part stores a damaged photo | checksums of each file, or of the whole .tgz, and the hash taken when it was looked through | `a_part_cut_off_or_damaged_says_so_and_gives_only_what_is_sure` |
| A part made to crash or fill memory | bounded windows and JSON, no path of an archive is ever written to | `any_bytes_end_without_a_panic`, core's `hostile.rs` |
| A second import doubles the library | an id of the bytes; every photo of that size compared | `an_export_comes_in_from_its_parts_each_photo_once` |
| A second try brings back what a person deleted | what came in is marked, and left alone | `trying_again_takes_the_part_that_was_missing_and_nothing_a_person_took_away` |
| A locked photo shows, as its folder looks like an album | the folder's name comes first, and its own details | `what_google_had_locked_is_hidden_wherever_it_lies_and_makes_no_album` |
| A locked photo stays shown, its details coming later | it is hidden with its parts before anything else is read of them | `a_photo_whose_details_come_later_and_say_locked_is_hidden_then` |
| An import hides what a person shows | only what it brought in and nobody changed | `what_a_person_shows_or_had_already_stays_shown_and_is_counted` |
| A hidden photo's video shows by itself | it shows only as its picture does | `a_moving_half_is_hidden_and_in_trash_with_its_picture` |

## Facts

What a photo has beyond its first fields (who is on it, archived, what it goes
with, that its source's details are missing) is read and written in one place
(`core/photos/core` `facts.rs`), so that where it is kept can change. One file
is always one entry with its own original: a group of files is a link from
each part to the photo it shows as, so nothing that frees originals knows of
groups, and a part whose photo is gone shows by itself.

Two facts say where a photo came from: `import`, the export that brought it in,
and `touched`, that a person changed it since. `Photos::change` is a person's
change and says so; an import's own, or a pass's that reads a file again, is
`change_own`. It is a mark that is only ever set, not a time that is compared:
two devices that change one photo at once keep it, whichever wrote last. An
import may hide what Google had locked only while a photo is `untouched`.

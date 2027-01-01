# Memories, as built

What is built of "Memories: the spec" ([photos.md](photos.md)): the row, the kinds, the
slideshow, making an album or a video, never again, and the switches.

For programs, the command and Monty: `photos.memories`, `commonty photos memories`. A program
given some albums is told memories of their photos alone; while memories are off it is told so.

Which memories a day has is worked out from the library each time it is asked for
(core/photos/core/src/memories.rs) and never kept, so what is hidden, deleted or put away is in
none from that moment. A trip is 2 to 60 days more than 50 km from where the person was on
most days of the half year before and after. An event is 20 photos or more within 8 hours. What
just ended is shown for a week, then in later years on its days. What a device sees in a tile
(sharpness, likeness, a receipt) is plain sums (core/photos/render/src/seen.rs), kept sealed on
that device; a photo not looked at yet is taken as it is. Kept for the account: what was put
away (`photos/memories-away`) and which were seen in the last 60 days (`photos/memories-seen`).

A photo's days are those its date may mean, as the person corrected it (`span`, dates.rs), and
each kind takes only what is surely of its time:

| Its date | On this day, events, trips, where home is | Best of a month | Best of a year, then and now | Asked for by days |
| --- | --- | --- | --- | --- |
| a minute, a day | yes | yes | yes | that day is in them |
| a month | no | yes | yes | all of the month is |
| a season | no | no | inside one year | all of it is |
| a year, about a year | no | no | yes | all of the year is |
| a decade | no | no | no | all of it is |

Two photos are one moment only where the minute of both is known, so scans of one day or one
year are not taken for the same picture. One whose day is not known is left out where it may be
of a day that was put away, and, if it has no place, of a day at a place that was.

| Threat | Met by | Tested |
| --- | --- | --- |
| A day or a place put away comes back in some kind | taken out of the photos before any kind is looked for, with those near it in time that have no place | `what_is_put_away_comes_back_in_no_kind` |
| It comes back on another device | one record for the account; while it cannot be read, or a later version's is in it, there are no memories | `photos_a_day_put_away_is_in_no_memory_on_any_device_until_it_is_taken_back`, `put_away_on_two_devices_apart_both_stay_away`, `what_a_later_version_put_away_is_kept_and_no_memory_is_shown_meanwhile` |
| A hidden, deleted or archived photo stays in one | worked out anew each time; an open slideshow asks again at every change | `photos_a_memory_never_shows_a_hidden_deleted_or_archived_photo_that_nothing_tidied`, `photos_a_photo_hidden_or_deleted_leaves_its_memory_at_once_and_off_leaves_nothing`, tests/web/photos_memories.test.mjs |

A collage opens in its own page with the memory's photos and name, and goes back to the memory.

A video (app/photos/src/photos_film.rs) is 1080 lines, lying or standing as most of its photos do,
3.2 seconds a photo. The app draws every picture of it (core/photos/render/src/show.rs); ffmpeg
only puts them together with the music, contained as it is over a film, and writes into memory,
so that nothing of it is unsealed on a disk. It is added to Photos. No music comes with it: the person picks a file of their own, or there is none. For programs: `photos.video`,
`commonty photos video`, of the best photos of the days named.

| Threat | Met by | Tested |
| --- | --- | --- |
| A video is made with a photo hidden, deleted or put away meanwhile | each is looked up again before it is drawn and all at the end; then it is made again without it | `photos_a_video_is_not_made_with_a_photo_hidden_or_put_away_meanwhile` |
| A blurred part of a photo shows in a video | drawn with its edits, or left out where they can't be read | `photos_a_video_shows_a_photo_with_its_edits_or_not_at_all` |
| A music file that is none reads other files | only sound formats, in ffmpeg's sandbox | `music_that_names_other_files_is_refused_and_an_error_ends_it` |
| A collage brings back photos of a day put away | its picture is in no memory | `photos_a_collage_is_in_no_memory` |
| A program given some albums sees or adds more | memories of their photos alone, and no video | `photos_a_programs_memories_are_of_the_albums_it_was_given_alone` |

## Measured

A video of 5 photos (16 seconds) takes 10 seconds on 4 cores, and has 3 MB.


The limit under which a photo counts as blurred (`BLURRED`, 40) was set on seven openly licensed
pictures that come with scikit-image: sharp they have 380 and more; blurred by half a percent of
their width, five of them have under 100. A tile is small, so a slight blur does not show in it.

## Left open

- A video is made on Linux alone, where the app finds ffmpeg and can contain it. Elsewhere it is not offered.
- Nothing tells whether eyes are open: `eyes` (core/photos/render/src/seen.rs) is where a model
  would be asked. Receipts are told by how a tile looks, tried on drawn pictures only.
- Films are in no memory.
- A person is put away once there are people.

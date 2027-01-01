# Memories, as built

What is built of "Memories: the spec" ([photos.md](photos.md)): the row, the kinds, the
slideshow, making an album, never again, and the switches.

Which memories a day has is worked out from the library each time it is asked for
(core/photos/core/src/memories.rs) and never kept, so what is hidden, deleted or put away is in
none from that moment. A trip is 2 to 60 days more than 50 km from where the person was on
most days of the half year before and after. An event is 20 photos or more within 8 hours. What
just ended is shown for a week, then in later years on its days. What a device sees in a tile
(sharpness, likeness, a receipt) is plain sums (core/photos/render/src/seen.rs), kept sealed on
that device; a photo not looked at yet is taken as it is. Kept for the account: what was put
away (`photos/memories-away`) and which were seen in the last 60 days (`photos/memories-seen`).

| Threat | Met by | Tested |
| --- | --- | --- |
| A day or a place put away comes back in some kind | taken out of the photos before any kind is looked for, with those near it in time that have no place | `what_is_put_away_comes_back_in_no_kind` |
| It comes back on another device | one record for the account; while it cannot be read, or a later version's is in it, there are no memories | `photos_a_day_put_away_is_in_no_memory_on_any_device_until_it_is_taken_back`, `put_away_on_two_devices_apart_both_stay_away`, `what_a_later_version_put_away_is_kept_and_no_memory_is_shown_meanwhile` |
| A hidden, deleted or archived photo stays in one | worked out anew each time; an open slideshow asks again at every change | `photos_a_memory_never_shows_a_hidden_deleted_or_archived_photo_that_nothing_tidied`, `photos_a_photo_hidden_or_deleted_leaves_its_memory_at_once_and_off_leaves_nothing`, tests/web/photos_memories.test.mjs |

## Measured

The limit under which a photo counts as blurred (`BLURRED`, 40) was set on seven openly licensed
pictures that come with scikit-image: sharp they have 380 and more; blurred by half a percent of
their width, five of them have under 100. A tile is small, so a slight blur does not show in it.

## Left open

- The video and its music, and the collage.
- Nothing tells whether eyes are open: `eyes` (core/photos/render/src/seen.rs) is where a model
  would be asked. Receipts are told by how a tile looks, tried on drawn pictures only.
- Films are in no memory.
- A person is put away once there are people.

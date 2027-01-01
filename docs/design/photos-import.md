# Photos: import, and later facts

What is built. What Photos is to be is in photos.md.

## Facts

What a photo has beyond its first fields (who is on it, archived, what it goes
with, that its source's details are missing) is read and written in one place
(`core/photos/core` `facts.rs`), so that where it is kept can change. One file
is always one entry with its own original: a group of files is a link from
each part to the photo it shows as, so nothing that frees originals knows of
groups, and a part whose photo is gone shows by itself.

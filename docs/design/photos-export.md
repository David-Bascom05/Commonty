# The export's zip: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Exporting the library: the spec

Built: what a zip holds and how it is written (core/photos/core/src/export). Not yet: the export
itself, reading a zip back, the page and the command. Photos has no people yet, so that field is empty.

- Photos lie in `Photos/2026/12 December/`, as Files shows them; the hidden, when asked for, in
  `Hidden/`. A name is made safe for the strictest system, and two that differ in case or in how an
  accent is written are told apart, or one file would be unpacked over the other.
- A zip that was stopped is read from its start: each file whose sum is right stays, the rest is
  cut off. Nothing is kept of it but the zip itself.
- Each zip's `library.json` has its own photos and every album whole, so each opens by itself. Its
  form is in `READ ME.txt`, and a test holds every field to it.
- A favourite is five stars in the XMP, which other programs show, and a field of ours.

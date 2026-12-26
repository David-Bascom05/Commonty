# Writing a PDF back

`core/pdf/edit` (crate `commonty-pdf-edit`) is the editor's half of our PDF library ([pdf.md](pdf.md)). It
reads with `commonty-pdf` and has no parser of its own. Built: pages turned, taken out and put in another
order. No screen yet.

## A save

- An `Arrangement` says which pages the file is to have, in what order and how turned. It is a value, so undo
  is the one before it.
- `save` makes the new file in memory: every byte of the original, then one update with the changed objects,
  in the kind of cross-reference the file has. It is read back and compared before the caller gets it.
- The caller puts it in place with storage's `put_reader_on`, on the version it opened. Storage makes it the
  file only when it is whole, and keeps the version before.
- A page that leaves its node of the page tree takes along what the node gave it: size, crop, turn, fonts.

## Threats, each with its test (`tests/safe.rs`)

| What could go wrong | What holds |
|---|---|
| A save is cut short | the original is untouched, in the bytes and in storage; what was written opens as before or after, never between |
| A damaged file is made worse | refused when anything had to be guessed: repaired cross-reference, a revision loop, bytes before the header, an object not closed |
| A page our reader skipped is lost for good | refused when the page tree has a hole |
| A hostile file costs time or memory | the parser's `Limits` and `Cancel`; object numbers past 8,388,607 refused; each object stream decoded once |
| New parts of an encrypted file are left in the clear | refused until they can be encrypted |
| A wrong file is handed on | read back: each object nobody changed is where it was, the others are what was asked, the pages are right |

## What it does not do

- A deleted page is out of the document, not out of the file: its bytes are still there. Redaction needs a
  file written anew, and will make a new file beside the original.
- Bookmarks and links to a deleted page stay and lead nowhere.
- A signature still covers the bytes it covered. A reader may say that the file was changed after signing.

# Writing a PDF back

`core/pdf/edit` (crate `commonty-pdf-edit`) is the editor's half of our PDF library ([pdf.md](pdf.md)). It
reads with `commonty-pdf` and has no parser of its own. Built: pages turned, taken out and put in another
order, in the viewer's Pages view.

## A save

- An `Arrangement` says which pages the file is to have, in what order and how turned. It is a value, so undo
  is the one before it.
- `save` makes the new file in memory: every byte of the original, then one update with the changed objects,
  in the kind of cross-reference the file has. It is read back and compared before the caller gets it.
- The shell (`app/tauri/src/pdf.rs`) puts it in place with storage's `put_on`, on the version it opened. Storage makes it the
  file only when it is whole, and keeps the version before.
- A page that leaves its node of the page tree takes along what the node gave it: size, crop, turn, fonts.

## The Pages view

`app/web/shared/pdf/arrange.js`, opened from the viewer's bar where the app says the file can be saved: Files
today, not Mail. Every page small; dragged into another order (a finger holds first; Alt and an arrow from the
keyboard), picked with a click, turned a quarter, deleted after a question. Undo takes back one step at a time.

- Nothing is written before Save. Save stays in the view: the way out is Done, or Cancel while something is not
  saved, which asks first. So do the app's other ways out: going to another screen, locking and closing.
- A file that cannot be changed is refused when the view is opened, with why.
- The window sends pages and a session, never a file's name. The shell remembers which file and version a
  session was read from. A PDF from a mail has none, and is refused.
- When another device changed the file meanwhile, both versions are kept, and the view says so.

## Threats, each with its test (`tests/safe.rs`; the last two in `app/tauri/src/pdf.rs`)

| What could go wrong | What holds |
|---|---|
| A save is cut short | the original is untouched, in the bytes and in storage; what was written opens as before or after, never between |
| A damaged file is made worse | refused when anything had to be guessed: repaired cross-reference, a revision loop, bytes before the header, an object not closed |
| A page our reader skipped is lost for good | refused when the page tree has a hole |
| A hostile file costs time or memory | the parser's `Limits` and `Cancel`; object numbers past 8,388,607 refused; each object stream decoded once |
| New parts of an encrypted file are left in the clear | refused until they can be encrypted |
| A wrong file is handed on | read back: each object nobody changed is where it was, the others are what was asked, the pages are right |
| The window is made to write another file | a save goes to the file the session was read from, or nowhere |
| Another device's change is lost | saved on the version that was read: a newer one is kept beside it |

## What it does not do

- A deleted page is out of the document, not out of the file: its bytes are still there. Redaction needs a
  file written anew, and will make a new file beside the original.
- Bookmarks and links to a deleted page stay and lead nowhere.
- A signature still covers the bytes it covered. A reader may say that the file was changed after signing.

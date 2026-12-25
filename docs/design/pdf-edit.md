# Writing a PDF back

`core/pdf/edit` (crate `commonty-pdf-edit`) is the editor's half of our PDF library ([pdf.md](pdf.md)). It
reads with `commonty-pdf` and has no parser of its own. Built: pages turned, taken out and put in another
order, in the viewer's Pages view; text highlighted, notes, drawings and text put on, in the page being read.

## A save

- An `Arrangement` says which pages the file is to have, in what order and how turned. It is a value, so undo
  is the one before it.
- `save` makes the new file in memory, in the kind of cross-reference the file has. It is read back and compared
  before the caller gets it.
- Pages turned or moved, and marks (`append.rs`): every byte of the original, then one update with the changed objects.
  Where words were taken off or changed, that file is then written anew as below, or the update before would
  still have them. Not when it is signed, nor when it cannot be written anew safely: the update stands then.
- A page taken out (`rewrite.rs`): the file written anew, as an update would leave the page in it. What the
  trailer still leads to is copied, streams byte for byte, and numbered from 1. Earlier revisions go.
  - With the page go its notes, the form fields that were on it alone, its tags, its bookmarks (those below one
    that stay keep it, leading nowhere) and its named places. What pointed at it points at nothing.
  - Pages often share one list of fonts and pictures. What no remaining page's content names is taken off it, so
    the content of every remaining page is read, and a file where that fails is refused.
- The shell (`app/tauri/src/pdf.rs`) puts it in place with storage's `put_on`, on the version it opened. Storage makes it the
  file only when it is whole, and keeps the version before.
- A page that leaves its node of the page tree takes along what the node gave it: size, crop, turn, fonts.

## The Pages view

`app/web/shared/pdf/arrange.js`, opened from the viewer's bar where the app says the file can be saved: Files
today, not Mail. Every page small; dragged into another order (a finger holds first; Alt and an arrow from the
keyboard), picked with a click, turned a quarter, deleted after a question. Undo takes back one step at a time.

- The first Delete asks whether pages can be taken out of this file, before anyone arranges for nothing. The
  question says when the PDF is signed: written anew, it no longer matches its signature.
- Nothing is written before Save. Save stays in the view: the way out is Done, or Cancel while something is not
  saved, which asks first. So do the app's other ways out: going to another screen, locking and closing.
- A file that cannot be changed is refused when the view is opened, with why.
- The window sends pages and a session, never a file's name. The shell remembers which file and version a
  session was read from. A PDF from a mail has none, and is refused.
- When another device changed the file meanwhile, both versions are kept, and the view says so.

## Marks

A highlight (`marks.rs`) is the PDF's own kind of annotation with its look beside it, so other programs show
it. The look is multiplied onto the page as ink is, and the letters stay black. A page's `/Annots` is written
into the page itself; everything else on it stays as it was. A mark coloured anew stays the same annotation,
with who made it, its comment and the answers to it.

- The window draws the marks over the page's picture, which is made without them (`unmarked`), so that one can
  be changed and undone without the page drawn again
  (`app/web/shared/pdf/marks.js`): ours and other programs' highlights, notes, drawings and plain text
  boxes, for reading too. Other kinds are in the picture as they look, and cannot be changed yet.
- `Mark` in the viewer's bar, where the app says the file can be saved. A drag takes whole words, in the order
  the page writes them, so a column stays a column. A click takes one word, or picks a highlight to delete or
  colour. On a page without words, such as a scan, a drag makes a box. A finger moving down scrolls. The arrow
  keys go from word to word, with Shift over several, and Enter highlights.
- A note is the PDF's own `Text` annotation: a sign on the page, and its words in a popup, plain text only. Our
  sign is upright however the page is turned. A highlight can hold words too, its comment. While reading, a
  click on either shows them, with who wrote them and what others answered. Answers go with what they answer.
  Who made a note is not written into the file.
- A drawing is the PDF's own `Ink` annotation, one for each line, so Undo and Delete take one line. 2 points
  wide, round ends; a click is a dot. One finger draws and two scroll. There is no drawing from the keyboard;
  a line drawn can be picked, coloured and deleted from it. At most 50,000 points a drawing.
- Text on the page is the PDF's own `FreeText` annotation, in Helvetica, which every program has: no font goes
  into the file. It has the letters of Western Europe only, and another letter is refused with which one, before
  it is on the page. `lines.rs` breaks lines, for the window too (`lay`), and is where another font would go.
  The window draws the lines in the app's font, each made as wide as it is in Helvetica.
- Another program's text box that has a frame, a background or styles of its own stays in the picture as it
  looks, and cannot be changed yet. A plain one can be, and is then in our font.
- A signature is a drawing too, of several lines, drawn large in a popup and put on as wide as was chosen, its foot
  where the person clicked. The last one is kept for the next place while the PDF is open, and nowhere after. The
  Signature tool drags any drawing. It is ink and proves nothing.
- A note or a text is dragged elsewhere with its own tool. From the keyboard it goes where the arrow keys are.
- Undo, Save, Done and Cancel are as in the Pages view. Places are sent as on the page as shown, and turned
  back into the page's own space here.

## Forms

`fields` says where a form is filled in and `fill` puts values there (`core/pdf/edit/src/forms.rs`); the window's
half is `app/web/shared/pdf/fill.js`, opened with Fill in, which the bar has only for a PDF with a form.

- Text, tick boxes, one of several, and lists. Not offered: what the form locks, passwords (they would be kept in
  the file), buttons, and signatures.
- A value goes into the field with a new look for each of its places, in Helvetica as text on a page is, so the same
  letters can be typed. A state of a tick box that has its own look uses it.
- An old value is words taken off: the file is then written anew without it, unless it is signed. A copy of the form
  in XML (XFA) would still say the old values, so it goes too.
- No script of a form is run. One that works out its own totals (`/CO`) says so on the screen.
- What the file has shows in the page's picture. The kit's field over it is seen through until it is typed in or
  holds something not saved, or the file has a value and no look for it.
- Making new fields, and fixing a form's answers into the page, are not built.

## Signing

`sign` and `signatures` (`core/pdf/edit/src/sign.rs`; `der.rs` has the little ASN.1 they need). The window's half is
`app/web/shared/pdf/sign.js`: Sign in the viewer's bar, and what the signatures say over the pages.

- The signature is the PDF's own kind (`adbe.pkcs7.detached`), over the whole file but itself, with ECDSA on P-256 and
  SHA-256, in a field without a size on the first page. What is seen on the page is the drawn signature of Mark.
- The key is made inside `sign` for the one signature, from the system's random numbers, and forgotten when it is
  done. It is kept nowhere and has nothing to do with the device's key, so there is no PIN to ask for, and two signed
  PDFs cannot be told to be of one person.
- Its certificate is signed by itself and holds the typed name and nothing else. So it shows whether the PDF changed,
  and not who signed. The screen says so where one signs and where a signature is shown, for everyone's signatures:
  no authority is known here, and none is asked.
- A signature is one of: unchanged since; unchanged, with something added after it; not matching; or not checkable
  here. The bytes are compared with what was signed first: that they are others is known however it was signed. Then
  the signature is checked, if it is of a kind that can be: RSA of 2048 to 8192 bits (PKCS #1, or PSS with one digest
  and salt as long as it), P-256 and P-384, with SHA-256, 384 or 512. SHA-1 is not trusted.
- The last 20 are read, and it is said when there are more. One over 1 MB, or with a number over 64 bytes, is not read.
- The name stands in an element of its own, in one line and without letters that turn the writing round, apart from
  our words about it. Every signature that does not match is named. The day is what the signer's clock said, if there
  was such a day.
- Signing and checking work outside the sitting's memory. They stop when the PDF is closed, when the person cancels,
  and at a lock. A signed version is sent on as a saved one is.
- What is saved after signing is added after it, so the signature still matches what it was over.

## Redaction (`anew.rs`, `cut.rs`, `redact.rs`)

A new file beside the original ("lease (redacted).pdf", never over an existing one); the original stays as it is, and
unless the person says to replace it. Then the redacted PDF is
its next version, and the screen says that the version before is still kept, with everything in it. The new file is made from nothing with what the pages draw, so notes, form values, titles,
bookmarks, tags, scripts, attached files and earlier versions do not come along.

- Every page's content is run and written again. A letter whose middle is under a box goes; if one of a text object
  goes, the whole object is written with each run at its own place, so that no step tells how wide the letter was.
- Lines lose the points in a box (`cut`); a picture's samples there become zero, in its mask as well (`blacken`). A
  photo is decoded and written again. CCITT, JBIG2 and JPEG 2000 pictures under a box are refused.
- Words nobody sees go, but not those over a scan and outside the boxes. Layers that are off go.
- Looks of annotations and form answers become part of the page; web links outside the boxes stay unless the address
  holds a removed word. A black box is painted last.
- Refused, never guessed: damaged or encrypted files, fonts whose letters cannot be placed for sure.
- A photo that stays loses its place, date, comment and small picture, and whatever stands after its end.
- Read back: pages and sizes the same, no letter left in a box, pages drawn and compared outside the boxes. Removed
  words still found elsewhere are told to the person, with their pages, before anything is written.
- The proof is not ours alone: `tests/redact.rs` puts a word in every place a PDF can hold it, and looks for it in the
  new file with qpdf (every object and stream) and poppler (text, details, links, attached files, pictures). GitHub's
  runs require both programs (`COMMONTY_PDF_TOOLS`); the app does not hold them.
- Known limits: the gap's width shows; the letters used stay in the font.

## Threats, each with its test (`tests/safe.rs`, `gone.rs`, `marks.rs`, `forms.rs`, `sign.rs` and `redact.rs`; the last two in `app/tauri/src/pdf.rs`)

| What could go wrong | What holds |
|---|---|
| A save is cut short | the original is untouched in storage; an update cut anywhere opens as before or after, never between |
| A damaged file is made worse | refused when anything had to be guessed: repaired cross-reference, a revision loop, bytes before the header, an object not closed |
| A page our reader skipped is lost for good | refused when the page tree has a hole |
| A hostile file costs time or memory | the parser's `Limits` and `Cancel`; object numbers past 8,388,607 refused; each object stream decoded once |
| New parts of an encrypted file are left in the clear | refused until they can be encrypted |
| A wrong file is handed on | read back: each object is what was asked, or where it was; the pages are right |
| Words of a deleted page stay in the file | written anew from what is still used; a test looks for them in every place they can be |
| Words of a deleted or changed note stay in the file | written anew as well; a test looks for them. A signed file keeps them, and the guide says so |
| Something covered is only painted over | the new file is made from what stays, never from the old one with things taken out; qpdf and poppler look for it |
| A covered word is still said on another page | told before saving, with the pages |
| A box covers one letter here and another in other readers | letters are placed by the file's widths, or the standard fonts' own; else refused |
| A redacted file takes the original's place unasked | written to a name no file ever had; replacing is a choice of its own, asked twice |
| A note's words act as part of the window | set as text, never as markup; 20,000 letters at most, control characters dropped |
| A remaining page loses something with the deleted one | refused when what it draws with is among what goes; files damaged at random are saved right or refused |
| A mark takes something else off a page | only a mark that was read can be taken off, by its place; a list of annotations not read whole is refused |
| The window sends nonsense | places that are no number, off the page, or more than 10,000 are refused |
| A signature leaves out what was changed | it has to be over all but its own bytes, from the first to its end, and the gap has to hold just that signature; a test changes a byte at a time |
| Something is hidden in a later update | anything after the signed part is said to be added after signing |
| A made-up signature harms the reader | 20 at most, of 1 MB at most, numbers of 64 bytes at most; damaged ones are tested, and it can be stopped (`tests/signed.rs`) |
| A name passes for our words | one line, no letters that turn it round, an element of its own |
| A good signature is called a changed file | what cannot be checked is said to be so |
| The window is made to write another file | a save goes to the file the session was read from, or nowhere |
| Another device's change is lost | saved on the version that was read: a newer one is kept beside it |

## What it does not do

- What a deleted page shared stays: a picture another page shows, the letters in a shared font, a tag over two
  pages with its words, attached files, the title. Deleting is no redaction.
- A highlight or a drawing taken off is no longer on the page, but its place stays in the file's earlier bytes.
- Links to a deleted page stay and lead nowhere. Page labels are not counted anew.
- After pages are turned or moved a signature still covers the bytes it covered. A reader may say that the file
  was changed after signing.

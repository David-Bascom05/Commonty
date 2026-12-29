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
- The window sends pages and a session, never a file's name, but for a PDF to add: that must be one of the
  person's own PDFs, as the shell lists them. The shell remembers which file and version a
  session was read from. A PDF from a mail has none, and is refused.
- When another device changed the file meanwhile, both versions are kept, and the view says so.

## Crop (`crop.rs`)

`app/web/shared/pdf/crop.js`, under Arrange. The person draws a frame around what is to show, moves it or its corners (from
the keyboard with the arrows), on one page or as far from the edges on every page. A save writes each page's `/CropBox`
as an update, so a signature keeps its part. What lies outside is hidden and stays in the file, also in what the search and
Edit text read. The person is told so after the save, and that Redact takes things out for good. A page may be cropped
down to 18 points a side. Show whole pages puts every cropped page back to its `/MediaBox`; it is offered where one shows less (`cut` in
its size), and a page seen whole again is seen so only after the save.

White edges (`seen_part` in `blank.rs`) crops to what is seen, with 10 points of white left around it. The page is drawn and its
dots looked at, and the fields of a form count, also empty ones. On a scan, grey paper and dust are edges and any text over it is
not; a dark edge a scanner left is seen, so such a page keeps it. With Every page, pages of one size are cropped alike, by the
least any of them can lose. It is a frame like a drawn one until the person saves.

## Numbers and a watermark (`running.rs`)

`app/web/shared/pdf/running.js`, under More. A line at the top or the bottom of each page with its number (also of how many, with six
digits, or after words of the person's), the same words at the top or the bottom of each page, or large pale words across every page. They are drawn after the page's own content, as artifacts,
which no reader reads aloud. The mark in the artifact and a font by our name say they are ours, so they are changed and taken off again,
also after the page's text was changed. Taken off, the file is written anew without them.

- The page's own content is put in a state of its own once, so that one it leaves turned or scaled does not move the line. A
  page that closes a state it never opened is refused, with its number.
- They stand upright as the page is shown, however it is turned. After pages were moved or taken out they are put on anew.
- Numbers of another program are part of the page to us: Edit text or Redact takes them off.
- A watermark is words from corner to corner, or one picture (JPEG or PNG) for all pages, as wide or high as three fifths of the page, upright and pale.
  A PDF has one of the two. Edit pictures does not offer it: it is taken off where it was put on.
- Numbers over several PDFs (Bates): PDFs picked in Files, in the order of the list, each a copy beside its original ("lease (numbered).pdf").
  The shell opens one at a time, by a name it looks up among the person's own files, and says which number the next begins with. All are
  looked at before the first is written; one that is signed, damaged or wants a password is named, and none is numbered.
- The same to several (`several.js`): a smaller copy, one with a password or one with a watermark of each PDF picked in Files. One at a time and
  each for itself, so one that is refused is named and holds up none of the others. Each lock starts from random numbers of its own.
- A signed PDF is refused.

## Split by size (`parted.rs`)

Under More, Split into several PDFs, beside so many pages each and the contents list. Pages share fonts and pictures, so what some of them weigh is
not the sum of each: every part is measured as it would be saved, with as many pages as fit. A page that is larger alone becomes a part of its own, and that is said.

## The contents list (`contents.rs`)

Other programs call its lines bookmarks. `app/web/shared/pdf/contents.js`, under More: each line with its title and its page, and a
menu to move it, with the lines under it, up, down, under another or out. The window sends the whole list as it is to be; a line that was
there is named by its place in the list as it was.

- A line that stays keeps its object: where it goes, its colour, whether it was closed. One given another page is a new one.
- What a removed or renamed line said leaves the file: it is written anew. A signed file only gets an update, and keeps the old words.
- A list of over 5,000 lines or 16 deep was not read whole, and is refused rather than cut. The window takes 1,000.
- The list is read back, and each line must have its title, its depth and its goal.

## Links (`linked.rs`)

`link` puts links on a page, moves them, sends them elsewhere and takes them off; the window's half is `app/web/shared/pdf/linked.js`, opened with
Add or change links. Tests: `tests/linked.rs`.

- A link goes where the viewer would follow it: a page of the same file, or an address `links.rs` accepts. The core checks the address again, so
  the window cannot write another. `addressOf` (`parts.js`) turns what a person types into one.
- A link is named by its place in the list the viewer reads. One that starts a program or a script, or opens another file, is not in it, and stays as it is.
- One changed keeps its colour and frame, and where it is not given a new place, its place. A link that stands on several pages is changed on one alone.
- An address changed or taken off goes out of the file, as a note's words do; a signed file is not changed.
- Read back: the links of each page touched must be the ones asked for, in their places.

## Two PDFs compared (`app/shared/pdf/src/compare.rs`)

`app/web/shared/pdf/compare.js`, under More: the open PDF beside another of the person's, or beside an earlier version of itself, with a
list of the differences. Nothing is written.

- **Words** are matched over the whole of both files, so a page or a paragraph put in marks only itself. Words that stand once
  in both hold the two together; between them the longest common row is found, and very long stretches that differ much are told as one.
- What was only put in or taken out is told from where a page, a line or a sentence begins, if it can be.
- **Looks:** two pages are the same one if most words of the one went to the other. Each such pair is drawn, a dot for a
  point, and compared but for words that changed or moved. A difference of under a dot, and a few dots alone, are none.
- Limits: 400,000 words a file, 5,000 differences. A moved paragraph is told as gone in one place and new in another. A
  word that only looks different, such as one now bold, is told as "Looks different". Scans are compared by their looks alone.

## What it says of itself, and what it carries unseen (`details.rs`)

`app/web/shared/pdf/details.js`, under More. Title, author, subject and keywords are changed in the file's `/Info`. Its other account of itself (XMP)
would go on saying the old ones, and is taken out; a file that must have it for PDF/A is then no longer one.

The copy without hidden information is written anew, twice, so that nothing that is no longer led to is taken along. Gone are `/Info` and all XMP,
attached files and the notes they hang on, scripts and actions that start, send or fetch something, small pictures of pages, and
what other programs keep in it. Comments, links and hidden layers stay. A form keeps its answers, and its sums no longer work themselves out. The copy is
read back, and nothing is saved if any of it is still there.

## Pages of another PDF (`join.rs`)

A page of the PDF itself put in once more (`copy`) and an empty one (`blank`, with its size) go the same way: the file is its own guest, or one of
empty pages made for it is. A copy is a page of its own; the contents list goes on leading to the first one. A page is called blank (`blank.rs`) if nothing
at all is drawn on it. If it has a scan and no words, dust and paper that is not white do not count: the page is looked at in squares of 16 points, and none
may be darker than the paper by more than a speck makes it. Blank pages are only picked, never deleted unasked.

Several pages on a sheet (`sheets.rs`: 2, 4, 6, 9 or a booklet) are a copy on the paper of the first page, held the way the pages come out largest. Each page
is drawn whole, with its marks and answers, upright and in the middle of its place. Links, comments' signs, the contents list and the form stay behind.

Attached files (`attached.rs`) are those of the PDF's own list and those pinned to a page, each once. One is saved into Files beside the PDF, under a name
made safe, never opened from the viewer. Taken out, the PDF is written anew and read back, and its bytes are no longer in it; a signed PDF refuses that.

A picture (JPEG or PNG) is a guest too, as a PDF of one page that it fills (`album.rs`), as large as A4 on its longer side. In Files, Make a PDF does the same with
all pictures picked, in the order of the list: up to 500, and 200 MB together. The other way, Save pages as pictures draws each page as it is printed, with
its marks, into a PNG or a JPEG beside the PDF. A very large page gets as many dots as are drawn at all, not as many as asked.

Add PDF or picture opens one of the person's own PDFs for its pages alone (`add`), under a session of its own that the window
closes again. Its pages are placed like the others, and `save` and `extract` say of each which session it is `from`.

- The other PDF is first written anew with the pages asked for alone, so nothing of the rest can come along. Its
  objects then follow the file's own under new numbers, as an update: the file's own bytes stay, unless a page goes.
- Its form fields hang under one of their own ("pdf2"), or a name both have would be one field. A font for typing
  that both have by one name gets another name.
- A layer that was hidden stays hidden. Its bookmarks come after the file's own. A place by a name becomes the place.
- Its tags, attached files and scripts of the whole file do not come, nor does a signature: it was for another file.

## Marks

A highlight (`marks.rs`) is the PDF's own kind of annotation with its look beside it, so other programs show
it. The look is multiplied onto the page as ink is, and the letters stay black. A page's `/Annots` is written
into the page itself; everything else on it stays as it was. A mark coloured anew stays the same annotation,
with who made it, its comment and the answers to it.

- The window draws the marks over the page's picture, which is made without them (`unmarked`), so that one can
  be changed and undone without the page drawn again
  (`app/web/shared/pdf/marks.js`): ours and other programs' highlights, notes, drawings, plain text
  boxes, for reading too. Other kinds are in the picture as they look, and cannot be changed yet.
- Mark up in the viewer's bar, and Text and Signature under Fill and sign, where the app says the file can be saved. A drag takes whole words, in the order
  the page writes them, so a column stays a column. A click takes one word, or picks a highlight to delete or
  colour. On a page without words, such as a scan, a drag makes a box. A finger moving down scrolls. The arrow
  keys go from word to word, with Shift over several, and Enter highlights.
- A line under or through words is the PDF's own `Underline` or `StrikeOut`, taken as a highlight is, in the pens'
  colours. Its places are written as the words are read, however the page is turned. One whose words now run up or down
  the page keeps its look (below), as wavy lines do.
- A note is the PDF's own `Text` annotation: a sign on the page, and its words in a popup, plain text only. Our
  sign is upright however the page is turned. A highlight can hold words too, its comment. While reading, a
  click on either shows them, with who wrote them and what others answered. Answers go with what they answer.
  Who made a note is not written into the file.
- An answer is the PDF's own `Text` annotation with `/IRT`, the mark it answers, and hidden, as other programs write
  theirs, so that none draws a sign for it. Any mark can be answered but a text or a stamp, whose words are the page's,
  and not before it is saved. One answer can be taken off: what answered it then answers the mark. Who wrote an answer
  is not written into the file either.
- Comments in the viewer's bar lists the marks that hold words, or answers, page after page (`comments`, in portions as
  the search is). One leads to its place. A mark that says nothing is not in it.
- A drawing is the PDF's own `Ink` annotation, one for each line, so Undo and Delete take one line. 1, 2 or 4 points
  wide, round ends; a click is a dot. One finger draws and two scroll. There is no drawing from the keyboard;
  a line drawn can be picked, coloured and deleted from it. At most 50,000 points a drawing.
- A shape is the PDF's own `Line`, with `/LE` for an arrow's head, `Square` or `Circle`: a line 1, 2 or 4 points
  wide, and nothing in it. A picked one is held by its ends or corners. Enter puts one in the middle of what is seen,
  and the arrow keys move it, with Shift its end. Another program's that is filled, dashed, clouded, measured or has
  another head keeps its look (below).
- Text on the page is the PDF's own `FreeText` annotation, in Helvetica, which every program has: no font goes
  into the file. It has the letters of Western Europe only, and another letter is refused with which one, before
  it is on the page. `lines.rs` breaks lines, for the window too (`lay`), and is where another font would go.
  The window draws the lines in the app's font, each made as wide as it is in Helvetica.
- Another program's text box that has a frame, a background or styles of its own keeps its look (below). A plain one can be, and is then in our font.
- A stamp is the PDF's own `Stamp` annotation, named `CommontyWords`: up to three lines of words in a frame, in
  Helvetica, made bold by a line around the letters. The first line is large, and under it the day it was put
  there, if the person wants. Its size is read back from its height. The words put last are offered for the next
  place while the PDF is open. Other programs' stamps keep their look (below).
- A picture is a `Stamp` annotation too, named `CommontyPicture`, whose look paints it (`photo.rs`). A JPEG goes in as
  it is but for what its camera wrote beside it, such as where it was taken, and is turned as it was held; a PNG is
  packed again, with what is clear in it. It is one of the person's files, or one they pick in the system's dialog: at most
  50 MB, and 100 pictures or 200 MB in one save. Moved or made larger, it keeps its shape, and nothing of it is written
  again. Taken off, it goes from the file as words do. The window asks for it by its place (`/<session>/<page>/mark<n>`), and
  before the save as one held for the open PDF (`/<session>/photo/<n>`). A look that is not as ours is written is
  kept (below). JPEGs in the colours of ink, HEIC and WebP are refused.
- A text, a stamp or a picture on a page turned after it was put there keeps its look as it lies (below), until the page
  is turned back.
- A mark of another program that we would not draw alike keeps its look (`Kept`): filled, dashed, clouded or measured
  shapes, outlines, wavy lines, dressed text boxes, stamps, insertions. It is moved, commented on, answered and
  deleted, and a stamp made larger; its colour, its line and what stands on the page are not offered, for its look
  would no longer be its own. A move shifts `Rect`, into which a reader fits the look, and every other place the
  annotation says; nothing else of it is written. It stays in the page's picture, so a page is read as fast as before, and
  mixes with what is under it as it should. Only one being changed is left out of it (`/bare/<place>-<place>`), and its own
  picture lies over the page until it is saved (`render_clear`).
- What would lose something stays as it is, and says why when it is picked (`Stays`): one its author locked, one that is
  one with another, one that holds a file or a sound, and one that says what another program is to black out. It can be
  answered. One without a look shows nothing on our pages, and cannot be picked.
- A signature is a drawing too, of several lines, drawn large in a popup and put on as wide as was chosen, its foot
  where the person clicked. The last one is kept for the next place while the PDF is open, and nowhere after. The
  Signature tool drags any drawing. It is ink and proves nothing.
- A note or a text is dragged elsewhere with its own tool. From the keyboard it goes where the arrow keys are.
- Undo, Save, Done and Cancel are as in the Pages view. Places are sent as on the page as shown, and turned
  back into the page's own space here.

## The page's own pictures (`shifted.rs`)

`pictures` says which pictures a page itself draws and `shift` moves, sizes or takes them out; the window's half is `app/web/shared/pdf/shift.js`, opened with
Edit pictures. Tests: `tests/shifted.rs`, with poppler as the judge.

- A picture is written where it stood among what is drawn, so what lies over it still does. What cuts it off, a box or a round path, moves along with it.
- Programs often put a picture in a box that cuts off the rest. It is then written just after or before that box. If something else is drawn on both
  sides of it there, or it is laid on through a soft mask, it is refused: it can be taken out, not moved.
- A picture inside a drawing that the page uses as one thing is part of that drawing, and not offered.
- After each change the page is drawn anew and compared away from the two places. Taken out, the picture's data goes too, unless another page shows it.

## The page's own text (`retype.rs`)

`typed` says which lines of a page can be changed, and `retype` changes them; the window's half is
`app/web/shared/pdf/retype.js`, opened with Edit text in the bar. Tests: `tests/retype.rs`.

- A line is what the page writes one after another at one height. Spaces that are only left out between words are
  shown as spaces. Text in a form (`Do`), along a curve (single letters aslant), unseen, of a Type 3 font, or that does not say what it reads as is
  not offered; nor are letters written from right to left, whose order on the page is not the one read.
- Only what differs is set anew: what is the same at the line's start and end stays as it was written, and the end
  moves along. Each operation that shows text ends where it ended, so nothing after the line moves. The page's
  other instructions stay byte for byte.
- A new letter is in the font of the letter it replaces where that font surely has it: used on the page, or the font is
  whole. Else the whole word is in the standard font that looks most like it, which is not put into the file.
- A line may run at any angle, a paragraph too: all is reckoned along the line and across it. The window gets its box as
  if it were level, about the same middle, and the angle. What has to look the same is told by small boxes along the
  line, as one around it would hide half the page.
- `ActualText`, `Alt` and `E` around a changed line said the words before, and go. Those in the structure tree, titles
  and bookmarks stay: this is no redaction, and the guide says so.
- The page is drawn before and after, and has to be the same away from the line, or nothing is saved. The file is
  written anew, so the words before are not in an earlier part of it. A signed PDF is refused.
- The window asks for a draft (`"retype"`): the PDF with all changes so far, open under an id of its own. The pages are
  drawn from it, so the person sees them as they will be. Saving makes it again from the PDF as it is.
- Lines are one paragraph (`rewrap.rs`) where they stand under one another, as far apart, as large, and from the second on begin at the
  same place, and where no line had room for the next one's first word. Short lines with a capital after them stay apart, as
  they do in an address. Centred text, text set to the right and a table's rows are lines.
- A paragraph's lines are broken anew from the first change on, at the width they had, and again to one width if they were. Lines before the change
  stay, and so do those after it once a line begins with the same word as before, only higher or lower.
- A letter that goes to another line is still written by its own instruction, by a rise (`Ts`), so it keeps its font and
  colour and nothing after it moves. New words look like those they stand in for, or like the word before.
- A longer paragraph takes the free ground below it. Where something is drawn there, or the page ends, it is refused: nothing else
  moves. Lines and marks drawn with the text (an underline, a highlight, a link's place) stay where they are.
- What the page says is read again after the change and has to be the words before with the new ones in place.
- A line that stands alone stays one, and is refused if it would run off the page.

## Forms

`fields` says where a form is filled in and `fill` puts values there (`core/pdf/edit/src/forms.rs`); the window's
half is `app/web/shared/pdf/fill.js`, opened with Fill in, which Fill and sign has only for a PDF with a form.

- Text, tick boxes, one of several, and lists. Not offered: what the form locks, passwords (they would be kept in
  the file), buttons, and signatures.
- A value goes into the field with a new look for each of its places, in Helvetica as text on a page is, so the same
  letters can be typed. A state of a tick box that has its own look uses it.
- An old value is words taken off: the file is then written anew without it, unless it is signed. A copy of the form
  in XML (XFA) would still say the old values, so it goes too.
- No script of a form is run. The one line form programs write for a sum, `AFSimple_Calculate`, is read as what it says
  (sum, product, average, least, most), as is the one for how a number is written (`totals.rs`). The shell works those out while
  the person types and again at the save, in the form's own order; no one types over them. A form that works something out
  in any other way says so on the screen.
- The letters of a field the PDF has are changed by `make` too: each of its places is drawn anew with the answer it has, in one of the four fonts,
  and read back by page and place, as a file written anew has other numbers. An answer with a letter those fonts lack is refused.
- What the file has shows in the page's picture. The kit's field over it is seen through until it is typed in or
  holds something not saved, or the file has a value and no look for it.
- **Add fields** (`made.rs`, `app/web/shared/pdf/make.js`) puts on a text box of one line or more, a tick box, round buttons, a list, and a total
  of others, and takes any field off. The total is that same line, so other programs add it up too. A name is made one of a kind,
  as a form asks. Fields have a thin grey edge. Taking off one with an answer writes the file anew without it.
  A signed PDF is refused.
- `flat.rs` makes a form part of its pages, in a copy (Save with the form fixed, under More): what each field shows is drawn into the page, in its own
  look or, where the file has none, in ours. Fields, their scripts, signatures and hidden answers go, and the file is written anew without them. A button
  meant for the screen alone is left out. Comments stay as they are. An answer that cannot be drawn is refused, with its page, and never dropped.
- Round buttons of which one can be on are one field: each is put on with its answer, those with the same question belong together, and one
  alone is not saved. The question, and whether it must be answered, is the same for all of them. An answer can be taken back in Commonty.
- A new field's answer is written in Helvetica or Times, plain or bold, in a size (or as large as fits) and a colour that are chosen with its name
  (`Letters`). Every PDF reader has these fonts, so none goes into the file; their widths are in `lines.rs`, and a test holds them against what the
  viewer draws. Fields of other programs are written in whichever of the four looks most like theirs, by its name. Theirs cannot be changed.

## A password (`lock.rs`)

Under More: Save with a password, and, for a PDF opened with one, Save without the password. Each makes a copy beside the original
("lease (locked).pdf"), which stays as it is, so a forgotten password takes nothing with it.

- The copy is written anew with what the file still uses, locked with AES-256 (revision 6 of the standard's handler) and
  read back with the password; without it, it must not open. The whole file is locked, its title too.
- The one password is the user's and the owner's: whoever has it may do everything. The rights a PDF can deny are for
  the other program to keep, so they are not offered.
- The key, the salts and what each string starts from come from the system's random numbers. The password goes to the shell once,
  is in no error, and is wiped after use, there and in the window's fields.
- A PDF with a password is changed as any other and keeps its lock, whichever of the kinds we read it has (`held.rs` runs every
  tool on each). Only two places write a PDF, an update and a file written anew, and both lock what they write with the
  file's own key; what was made is read back with that key, so the password is not asked for again and not kept.
  At no moment is there an open file. A pages view, a redaction or a smaller copy made of a locked PDF is locked too.
- What each string and stream starts from is a hash of the key, the place and the text, so no random numbers are wanted.
  The oldest kind (RC4) has the same key stream for every version of an object: whoever has two versions of such a file
  learns something of what differs. It is so in every program; a new password here makes it AES-256.
- Refused: a file whose attached files are locked otherwise than the rest, and the pages of a locked PDF put into another one,
  where they would be open.
- Whether a PDF says that it may not be changed is not asked, as before: whoever can open it can also free it.

## A smaller copy (`lighter.rs`)

Under More: Save a smaller copy, beside the original, for screen and paper (150 dots to the inch) or as small as possible (96).

- The pages are gone through once to learn how large each picture is drawn; a photo with more dots than that needs gets fewer,
  each the mean of those it stands for, and is written as JPEG. A picture that was kept whole stays whole where that is no larger.
- Only what is surely a plain photo is touched: gray or RGB of 8 bits, no stencil, no `Decode`, no colours that mean "clear". Scans
  in black and white, drawings, text and fonts are left, and so is a photo that would not lose a fifth.
- What was not packed is packed, small objects go together, and what nothing uses is left out.
- A copy that would save less than a twentieth, or less than 10 KB, is not made, and the person is told.

## A damaged PDF mended (`mended.rs`)

Under More, only in a damaged PDF: Save a mended copy, beside the original ("lease (mended).pdf"). The original is never written to.

- The reader (`core/pdf`) finds more than the file leads to. Without cross-reference data it scans for objects, and takes the later of
  two with one number. Where a node of the page tree cannot be read, the pages that say they hung in it stand where it stood, in the
  order of the file. A page whose node was read and no longer lists it was taken out, and does not come back. A lost catalog is made anew.
- The copy has the objects these lead to, numbered from 1, as `rewrite` writes them. A stream that breaks off is written with what
  could be unpacked of it. It is read back, object by object, before anyone gets it, and keeps its lock and password.
- Told, never guessed: pages missing by the file's own count, pages on which something they draw with is not there or not whole, pages
  whose place was not sure, and what of the contents list, the form and the attached files is lost. Where what leads to them is gone
  too, the words are "If it had". A picture's own data is not looked through: one that is damaged inside is not told.
- Not mended: a file with no page left, or with a lock that new parts could not have.
- `tests/mended.rs` makes its damaged files from ours: cut off, bytes changed or taken out, each part of the tree lost. qpdf finds
  no fault with the copies.

## Redaction (`anew.rs`, `cut.rs`, `redact.rs`)

A new file beside the original ("lease (redacted).pdf", never over an existing one). The original stays as it is,
unless the person says to replace it: the redacted PDF is then its next version, and the screen says that the version
before is still kept, with everything in it. The new file is made from nothing with what the pages draw, so notes, form
values, titles, bookmarks, tags, scripts, attached files and earlier versions do not come along.

- Every page's content is run and written again. A letter whose middle is under a box goes; if one of a text object
  goes, the whole object is written with each run at its own place, so that no step tells how wide the letter was.
- Lines lose the points in a box (`cut`); a picture's samples there become zero, in its mask as well (`blacken`). A
  photo is decoded and written again, and a scan (CCITT, JBIG2) becomes plain samples made small. That goes for every
  scan of the file, covered or not: in JBIG2 one page's scan can lean on letter shapes it shares with another's.
- A picture that cannot be read whole is refused, with its page: what is left out of it nobody could tell.
- Words nobody sees go, but not those over a scan and outside the boxes. Layers that are off go.
- Looks of annotations and form answers become part of the page; web links outside the boxes stay unless the address
  holds a removed word. A black box is painted last.
- Refused, never guessed: damaged files, fonts whose letters cannot be placed for sure.
- A photo that stays loses its place, date, comment and small picture, and whatever stands after its end.
- Read back: pages and sizes the same, no letter left in a box, pages drawn and compared outside the boxes. Removed
  words still found elsewhere are told to the person, with their pages, before anything is written.
- The proof is not ours alone: `tests/redact.rs` puts a word in every place a PDF can hold it, and looks for it in the
  new file with qpdf (every object and stream) and poppler (text, details, links, attached files, pictures). GitHub's
  runs require both programs (`COMMONTY_PDF_TOOLS`); the app does not hold them.
- Known limits: the gap's width shows; the letters used stay in the font.

## Threats, each with its test (`tests/safe.rs`, `gone.rs`, `marks.rs`, `forms.rs` and `redact.rs`; the last two in `app/tauri/src/pdf.rs`)

| What could go wrong | What holds |
|---|---|
| A save is cut short | the original is untouched in storage; an update cut anywhere opens as before or after, never between |
| A damaged file is made worse | refused when anything had to be guessed: repaired cross-reference, a revision loop, bytes before the header, an object not closed |
| A page our reader skipped is lost for good | refused when the page tree has a hole |
| A hostile file costs time or memory | the parser's `Limits` and `Cancel`; object numbers past 8,388,607 refused; each object stream decoded once |
| New parts of an encrypted file are left in the clear | every writer locks them; the test looks for them in the bytes |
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
| The window is made to write another file | a save goes to the file the session was read from, or nowhere |
| Another device's change is lost | saved on the version that was read: a newer one is kept beside it |

## Beside Acrobat and Stirling PDF

What a person can do with a PDF in each. Acrobat is the paid desktop program, Stirling PDF its own server with all its
parts. From their help pages as a search showed them in December 2026, not from trying them: "?" is what those did not say.
**Same**: a person gets the same done. **Different**: done another way, or less of it. **Missing**: not here yet.

| | Acrobat | Stirling PDF | Commonty |
|---|---|---|---|
| Read, search, zoom, contents list, links | yes | yes | same |
| Two pages side by side, full screen | yes | ? | same, not full screen on every phone |
| Pages turned, moved, taken out | yes | yes | same |
| PDFs joined | yes | yes | same |
| Pages taken into a PDF of their own | yes | yes | same |
| Split into many files, by pages, size or bookmarks | yes | yes | same |
| Crop | yes | yes, white edges by itself | same |
| Page numbers, also with leading zeros and words | yes | yes | same (`running.rs`) |
| Numbers that run on over many files (Bates) | yes | ? | same |
| Watermark | words or a picture | words or a picture | same: words across the page or a picture in its middle |
| Bookmarks made, renamed, moved | yes | yes | same (`contents.rs`) |
| Two versions compared | yes | yes | same, also with earlier versions the file has here (`compare.rs`) |
| Text of the page changed | yes | yes | different: a line or a paragraph, at any angle; not in a drawing |
| Pictures put on | yes | yes | same, JPEG and PNG |
| Pictures of the page moved, sized or taken out | yes | ? | same, but for those inside a drawing (`shifted.rs`) |
| Highlights, notes, drawing, shapes, stamps, answers | yes | yes | same |
| Forms filled in | yes | yes | same, with sums; no other scripts are run |
| Form fields made | yes | ? | same, in four fonts |
| Form made part of the page | yes | yes | same, in a copy (`flat.rs`) |
| Signed by drawing | yes | yes | same |
| Signed with a certificate | yes | yes | waits for the owner |
| Blacked out for good | yes | yes | same: the words, pictures and earlier versions under a box are gone, and it says what is still said elsewhere |
| Every place of a word blacked out at once | yes | yes | same, in text; not in scans |
| Hidden things taken out (title, author, attachments, scripts) | yes | yes | same, in a copy (`details.rs`) |
| Title and author changed | yes | yes | same (`details.rs`) |
| Password put on, taken off | yes | yes | same |
| What may be done with it limited (no printing) | yes | yes | not planned: other programs need not obey it |
| Made smaller | yes | yes | same |
| Print | yes | ? | same, not on Android |
| Several pages on a sheet, booklet | in Print | yes | same, as a copy to print (`sheets.rs`) |
| Attachments seen, put in, taken out | yes | yes | same, up to 50 MB each (`attached.rs`) |
| Links put on, changed, taken off | ? | ? | to a page or an address (`linked.rs`) |
| Pages as pictures, pictures as a PDF | yes | yes | same, PNG and JPEG (`album.rs`) |
| Distances and areas measured | yes | ? | same, at the plan's scale; not kept in the PDF (`measure.js`) |
| Blank pages found and taken out | ? | yes | same: they are picked, the person deletes them (`blank.rs`) |
| A page put in twice, a blank page put in | yes | yes | same |
| Words of a scan recognised | yes | yes | waits for the owner |
| To and from Word, Excel | yes | yes | not here: belongs to the documents app |
| Kept on the person's own devices, no server that sees it | the desktop program | the person's own server | yes |

### What a person coming from them would miss

What they notice first stands first; the order is our guess. "In them" says what their pages, or searches of them in December 2026, showed: "?" was not
looked up or not found, and nothing was tried in the programs. Size of what is left: **small** is a piece beside what is there, **middle** a new part of
the core with its own tool in the window, **large** several of those, or a change to how things work today.

| They would look for | In them | Here | Left to do |
|---|---|---|---|
| Words of a scan found, copied and searched | both | not built, waits for the owner: a library and a model | large |
| Word, Excel and PowerPoint made from a PDF, or a PDF from those | both, PowerPoint ? | not built here: belongs to the documents app | large |
| Signing with a certificate | both | built, not in the app: waits for the owner | small |
| Asking others to sign, in an order, and seeing who has | Acrobat | not built | large: mail, or a service of ours |
| Text in other than Western Europe's letters, when it is typed | ? | not built, waits for the owner: a font | middle |
| Text that is in a drawing, along a curve or written from right to left, changed | ? | not built | middle, large from right to left |
| Text that moves to the next page as a paragraph grows | ? | not built: a paragraph grows into free room only | large |
| The same done to many files at once | both | partly built: numbers, a smaller copy, a password, a watermark | middle with the other tools, large with steps put together by the person |
| Measurements kept in the PDF as marks | Acrobat | not built: they are shown and not kept | middle |
| The colour, line or words of a mark by another program changed, whatever its kind | ? | partly built: highlights, notes, drawings, plain shapes and plain text boxes; others are moved, commented on and deleted | middle |
| Photos in the colours of ink shown and put on rightly | ? | partly built, waits for the owner: a library | small |
| Tags for screen readers made and checked | Acrobat | not built | large |
| PDF/A for archives made and checked | ? | not built | large |
| A web page made into a PDF | ? | not built here | not planned |
| Print from a phone | ? | not built on Android | middle |
| Who may print or copy limited | both | not planned: other programs need not obey it | none |

## What it does not do

- What a deleted page shared stays: a picture another page shows, the letters in a shared font, a tag over two
  pages with its words, attached files, the title. Deleting is no redaction.
- A highlight or a drawing taken off is no longer on the page, but its place stays in the file's earlier bytes.
- Links to a deleted page stay and lead nowhere. Page labels are not counted anew.
- After pages are turned or moved a signature still covers the bytes it covered. A reader may say that the file
  was changed after signing.

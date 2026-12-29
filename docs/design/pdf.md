# Commonty's own PDF library

Commonty reads, draws and edits PDFs with its own code (`core/pdf`, crate `commonty-pdf`), for Pages first,
then Files and Mail. No outside PDF library is used or read: not pdf.js, hayro, pdfium or mupdf. The
specification is ISO 32000.

## What it must be

A PDF comes from outside: hostile input. Safe Rust only (`#![forbid(unsafe_code)]`), with limits on memory,
time, nesting, object count and picture size (`Limits`), no scripts, no launching, no network; links are
shown and opened on a click. A broken file shows what it can, or the file card, never a crash or a frozen
window. It runs off the window's thread and can be stopped (`Cancel`). A page of a normal document is
visible well under a second; only the visible pages are drawn.

## The document model (the editor builds on it)

The document is kept as it was read: each indirect object keeps its bytes (`Span`) and the revision that
defined it, each revision its cross-reference section, trailer and `startxref`, and the bytes before,
between and after are kept. An object nobody changed is written back by copying its bytes. `ObjId` is the
file's own numbering; `Document::size` is the next number never used. The lexer is public.

## Drawing

Our own Rust rasteriser draws a page (or a tile) into a bitmap that the window shows through a `pdf:`
scheme, only for the pages in view. Fonts never go to the web view: outlines are filled in Rust. The same
pixels on WebKitGTK, WebView2, WKWebView and Android, and tests that compare pictures in plain Rust. Text
for selecting, copying and searching comes from the parser, with positions.

A picture's rows are shared among up to four cores (`bands.rs`), and come out the same on one. A scan is brought to the
page's dots once and laid on them as it is, not blended a second time, which made it soft. A document keeps the fonts its
pages use and their letters' outlines, up to 256 fonts and 32 MB.

A layer the PDF has off as it opens (`layers.rs`, 8.11) is left out everywhere alike: the picture, the text and its
search, links, marks and form fields, and what a redaction takes over. What is written in it still moves the pen, so that
what follows stays in its place. The person switches layers under More (`app/web/shared/pdf/layers.js`): the open document
keeps what is on (`Document::show_layer`), and so does what an update makes of it, so all of the above follow. The list is the
file's own (`/Order`), all layers where it has none; a locked one stays, and of a group of which one shows at a time the
others go off. A redaction takes over what is shown then. The file changes only by Save (`keep_layers` in the editor).

## First version, later

First: cross-reference tables and streams, object streams, repair by scanning, Flate (with predictors), LZW,
ASCII85/Hex, RunLength and DCT; text with embedded TrueType, CFF and Type 1 fonts and the 14 standard fonts;
paths, colours, clipping, plain and JPEG pictures, simple transparency. Later: shadings, forms.

## Scans

Fax coding (`fax.rs`), JBIG2 (`jbig2.rs`) and JPEG 2000 (`jpx.rs`) are read by our own code, from the standards; the
arithmetic decoder of the last two is one (`mq.rs`). No library was added.

- What they may cost is bounded before it is spent: samples against the picture's limit, JBIG2's symbols and regions by
  a count of samples that goes with the page's size, JPEG 2000's blocks and precincts by number. A stop is heard within.
- What was read before a fault is shown, and `Picture::damaged` says so. Redaction refuses such a picture.
- A picture drawn smaller than it is comes as the mean of its samples. JPEG 2000 is then read only to the level needed.
- A mask can be finer than its picture (words over one coarse colour, as many scanners write): the finer size counts.
- Not read: JPEG 2000 with packet heads apart (PPM, PPT) or over 16 bits, JBIG2 with the twelve-pixel template or colour.
- `tests/scans.rs` has small scans by libtiff, jbig2enc and OpenJPEG, and JBIG2's rarer parts by a writer of the tests'
  own; each of those was read the same by poppler or jbig2dec.

## Fonts it carries

When a file names a standard font and does not embed it: Public Sans for the sans fonts, IBM Plex Mono for
Courier, and **Tinos** for Times (Regular, Bold, Italic, Bold Italic; SIL Open Font License 1.1, version
1.340 from Google Fonts, cut to the letters the standard encodings need: about 111 KB for the four).
`core/pdf/fonts/README.md` says where each file comes from, how it was cut, and holds the hashes. Symbol and
ZapfDingbats draw nothing, and leave a visible place, until a font for them is chosen. No other font is added
without asking.

## Where the viewer lives, and its door

Apps share viewers without depending on one another. A viewer that more than one app shows (the PDF viewer
first: Files, Pages, Mail, later the editor) is not in any app. It is in a shared place below the apps and
above core: `app/shared/<name>/` (Rust) and `app/web/shared/<name>/` (page code); no new top-level folder.
The direction is app -> shared -> core and never back. A shared viewer uses the kit and core's public tools
only, knows no app and not the device, and is handed what it shows and what it may do. `.github/layers.py`
refuses a shared crate that uses an app or the device, and an app that uses another app;
`.github/tests/test_web_layers.py` refuses the same in the page code (an app importing another app's screen,
shared code importing anything but the kit, vendored libraries and itself).

The library (`core/pdf`) is core: it reads, draws and writes PDFs and has no screen. The viewer (`app/shared/pdf`
and `app/web/shared/pdf`) is the thing with a screen. The door is small:

**In Rust** (`commonty-shared-pdf`), what an app does:
- `Sessions::open(bytes, &Cancel) -> Result<u64, Failure>`: the app got the bytes its own way (Files from
  storage, Mail from an attachment, Pages from an embed) and decides what may be opened. The id it gets back is what
  it gives its window code. `Failure` says why a file cannot be shown (not a PDF, locked, past a limit, too many
  open), and the app then shows its file card.
- `Sessions::close(id)` and `close_all()` (a lock).
- `Sessions::handle(&action)`: the one JSON action from the window, behind the shell's `pdf` command:
  `{ do: "info" | "unlock" | "text" | "links" | "contents" | "comments" | "search" | "arrange" | "close", session }` (`text` with `page`: the lines of a page with their boxes as the page is shown, in points from the top left; `search` with `query` and the `page` to begin at: the lines that hold every word with their boxes, as far as it gets in 20 ms, and `next`, the page to go on from; `links` with `page` and `contents`: see Links and the contents list), `arrange`: whether its pages may be changed, or why not), and `save`, which the shell answers ([pdf-edit.md](pdf-edit.md)). The shell registers the command and the `pdf:`
  scheme for tiles; it holds the `Sessions`.

**In the page** (`app/web/shared/pdf/pdf.js`):

    mountPdf(host, { session, call, title, actions, arrange, onClose }) -> { close(), holds(), save() }

- `session`: the id from `Sessions::open`.
- `call(action)`: the app's way to the shell's `pdf` command, `(a) => invoke("pdf", { action: a })`; the viewer adds `session`.
- `title`: the file's name (the file's own title when none), shown in the bar where the viewer has a Close of its own.
- `actions`: `[{ label, onclick }]`, buttons in the bar for what the person may do with this file here (put it in a
  page): the app's, not the viewer's. Save a copy and Print are in every viewer, but
  where the app has a Save of its own over it (`saves: false`): that one calls `save()`.
- `arrange`: true where the app opened a file the shell can save; the bar then has Pages.
- `holds()`: whether pages were changed and not saved, so that the app asks before it leaves.
- `onClose`: called when the person closes the viewer; given only where the app's screen has no name and no way back
  of its own (Mail), as the bar then shows both.
- Whoever mounts it keeps what it gives back and calls `close()` when its screen is left: a window holds eight.
- It imports the kit and nothing else; CSS under `.pdfv`.

Whoever builds on it (the editor included) adds actions to `Sessions::handle` and options to `mountPdf`, and keeps
this page true.

### Pages as pictures

`Sessions::tile(id, page, scale, stop)` (and `Viewer::tile`) draws one page to a PNG on the caller's thread, which must
be a worker and never the window's. A watchdog stops it after `Limits::page_ms` (`Failure::TooSlow`) or when `stop` is
stopped (`Failure::Stopped`); a panic inside the library ends in `Failure::Crashed`. The scale is clamped to 0.05..8 and
the bitmap against `raster_pixels` before it is allocated. The shell's `pdf:` scheme handler calls this from its own
worker and answers with the bytes; it is not in the JSON door, which carries no pictures.

### The window half

`mountPdf(host, { session, call, tileUrl, begunUrl, title, actions, onClose })`: `tileUrl(session, page, scale)` is the app's address
for a page's PNG (the shell's `pdf:` scheme). The PNG only goes to the window
beside it: up to four million bytes are not packed at all, more are packed quickly, and it is in gray where the page has
no colours. The viewer asks for three pages at a time, the nearest to what is
read first, and for the page being read even when three are on their way, so a page scrolled past is not drawn and holds
nothing up. Its words and links are asked for with its picture. Where a page lies is looked up once a scroll and not for
each picture: with hundreds of pages, each such look lays them all out. Only a page near the view is a layer of its own
and holds sizes of its own, or each scroll and zoom pays for all of them. A page flown past shows its number until its
picture is there. It asks only for pages within one and a half
screens of the view
and lets go of the rest, at scales in steps of a quarter so a resize does not ask again, at most 16 million pixels a
page. Over each picture sits an invisible text layer for selecting: one span per line, placed in percentages of the
page, its letters as tall as the line and stretched to its length, so a selection lies on the words and a copy has the
page's lines.
The first page's picture is begun in Rust as soon as the file is open (`Viewer::begin`): the window says with the opening
how wide it is (`roomOf`), and takes the picture from `begunUrl`. If the window turned out another size, the page is asked
for as any other. Of a long PDF three pages are laid out first and the others once the first is painted; its words and
links come after it too. After a step of the zoom the pages in view are asked for before the new size is laid out; a pinch
or a turning wheel asks when it stops. The pages are plain blocks with a line around them: a flex column takes twice as
long to lay out, and a soft shadow without a graphics card longer to paint than the page. What
is written into the bar, such as the page number, is written after all is measured, and the pages are laid out apart from
the bar (`contain`): each measurement after a change would lay out every page again.

The viewer's bar is one `c-toolbar`: symbols, each with its name on hover, in the groups View, Mark up, Fill and sign and
Arrange, then the search, Save a copy and Print. Below 1080 pixels (of the viewer, not the window) each group is one
symbol with a menu of the same things; below 620 the search is a symbol too, which takes the row while it is used, and Contents is under More. The
bar stays while the person changes the PDF: what is under way is pressed, pressed again it is left, and another tool
leaves it first, with the question if something is not saved. Its own row below has what belongs to it: what to do, the
colours, Undo, Done and Save. Only the Pages view takes the bar's place.

Reading: the page number, which can be typed; the size (Fit width, Whole page, 50 to 400 %), also by
Ctrl with the wheel, `+`, `-` and `0`, and by two fingers, with the place under the pointer kept; the search (Ctrl+F,
Enter and Shift+Enter or its two buttons, Escape), which starts at the page being read and marks the words themselves. It shows the first match while the rest is looked
for, a few pages at a time, and keeps at most 20,000. Where no page has any text, as in a scan, it says "No text to search".

A scan of 300 pages, 200 MB, each page 2480 by 3508 dots, in the app's window (an optimised build, 4 cores, no graphics
card): the first page after 0.2 s, of which 0.08 s is reading the file from disk (0.12 s from the app's own storage); a
page jumped to after 0.10 to 0.16 s; the next page is there already; a new size drawn sharp after 0.10 to 0.15 s. With the
text a scanner puts under it, the first match on a page near shows after 0.04 s, and all 300 pages are looked through in
0.3 s. A file of more than 256 MB is not opened, and is told so: all of an open one is in memory.
The pages take the focus at opening, so the arrows, Page Down, Home and End scroll them. A window made wider or
narrower keeps what was at the top.

### Save a copy, and Print

Both are in the bar, also Ctrl+S and Ctrl+P. The copy is the PDF as it was last saved. The shell answers `copy`: it
knows the bytes and the name (without folders, always ending in `.pdf`), and the person picks the place in the system's
dialog. The window names neither.

Print puts the pages as pictures, drawn as they show with their marks and answers, into the window and calls its own
print dialog, so nothing is written to a file on the way. WebKit holds every page of a
print as an open picture until the next one (300 A4 pages at 150 dots to the inch took 3.3 GB), so a long PDF goes in parts of up to
200 pages (`parts.js`), one after another: about 1.8 GB at most. Up to about 25 A4 pages have 200 dots to the inch, more have 150. A part has an even number of pages, so
that both sides of a sheet are in one. Taking a part's pages away does not harm the print under way. WebKit's `print()` comes back before the person has answered the dialog, so the
pictures stay until the next print, ten seconds after the PDF is left, or a lock. A page that cannot be drawn stops it
and is named. A page is made as large as the sheet has room for, by heights in percent: WebKit's `100vh` is the window's height
on paper too. Android's web view has no printing, so Print is not offered there.

### Links and the contents list

`core/pdf/src/links.rs` reads two goals and no other: a place in the same file (by page, by the old names and the tree
of names) and an address that starts with `http:`, `https:` or `mailto:`, in plain ASCII, a mail's without what
follows its `?`. Scripts, programs, other files and forms sent away are passed over. Names, links, headings and depth
are bounded, and a list that goes round ends. A link inside the file scrolls there; an address is shown whole and
asked about, and the shell opens it by the link's place (`openLink` with `page` and `index`): the window never names
an address. The contents list opens beside the pages (over them on a phone) with the heading being read marked. Back,
or Alt+Left, returns from either.

### Encrypted files

The standard security handler, in every version there is: RC4 with 40 to 128 bits, AES with 128 (`AESV2`) and with 256
(`AESV3`, revisions 5 and 6), through `core/pdf/src/crypt.rs`, whose MD5, RC4 and AES are written there and held to
their published test vectors; SHA-2 is the `sha2` the app has already. Every string is opened where it lies at open, and
a stream's bytes when they are asked for, by the key of the object that holds them (cross-reference streams and the
encryption dictionary are not encrypted). `core/pdf/tests/support/locked.txt` has files qpdf locked, one of each kind.

With the empty password a file opens without being asked. One that wants a password is held closed by `Sessions`, under
its id: `info` answers `{ locked: true }` and nothing else is answered, so Files, Mail and Pages open it as any other.
The viewer asks for the password in the place of the pages, and `{ do: "unlock", session, password }` answers whether
it opened, the user's password or the owner's. A wrong one is an answer and not an error.

The password is never kept: the field is emptied as it is read, the shell wipes it once it was tried, and it stands in
no error, log or setting. What stays in memory is the key made from it, with the open PDF, until that is closed or the
app locked. A file opened again asks again. A copy saved has the file's own bytes, so it wants the password too, and
so does one that was changed (`docs/design/pdf-edit.md`, A password).

A file with a handler or a version of another kind (public keys) says that it cannot be read here.

### Two pages, and the whole screen

Two pages side by side is a grid of two columns, the first page alone in the second one if it is a cover. It is a way to look and no change to the PDF, and
the next PDF opens as the last was left, until the app is closed. The page being read is the left one of the two.

Small pages at the side (`small.js`) go where the contents list and the comments do, one of the three at a time. Only those near are asked for.

Full screen (`full.js`) is the viewer's own element on the whole screen, by the web view's own way, so the kit's popups open over it. Each page, or two, has
one screenful, so a turn is a scroll by the view's height. While it is on, the keys and the wheel turn pages and nothing else of the viewer has them.
It is offered while reading, and only where the web view can do it. If the system refuses it all the same, the viewer fills the app's window.

### Where it opens

- Files: `kinds.js` gives a name ending in `.pdf` to `pdf.js`, which asks `open_pdf` (a file of the person's own, not a
  shared space's) and mounts the viewer. A failure is said there, with its words to copy. Every key in it is the
  viewer's: Delete takes a page or a mark, never the file. To the file beside it, changes not saved are asked about.
- Pages: a file block opens the same `file` screen, so a PDF in a page shows in the viewer with no code of Pages'.
- Mail: a PDF attachment has a View button beside Save (`open_mail_pdf`); the viewer fills the mail screen.

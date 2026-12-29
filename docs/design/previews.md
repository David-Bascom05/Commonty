# File previews

A file is shown as what it is: a part turns in 3D, a board has its layers.
David, 2026-12-25: in Git first, in Files through the same entry, and every
type that has a viewer has a visual change too.

## Where it is

- `app/web/shared/preview/preview.js` is the only entry. An app gives a
  file's name, size, a way to its bytes and what it would show without a
  viewer; it gets an element, or null for a type without a viewer.
  `preview` shows a file, `changed` a file before and after.
- `open.js` is the frame: the ways to look (3D and Text; Side by side,
  Overlay and Text), the size, the view's tools, and the way back to the text.
- `worker.js` reads the file in a worker of its own; `read/` holds the readers
  and what makes a mesh ready to draw. `view3d.js` draws with WebGL2 and
  knows no file type: it takes parts with names, colours, triangles and edges
  (`read/mesh.js`), whoever made them.
- The app's window asks for a file's bytes with Git's `bytes` action
  (core/git/remote/src/app.rs): the device's own copy, the object itself for
  one kept with Git LFS, at most 64 MiB, in pieces of 3 MiB so that no answer
  holds the page. Only the member's own repositories: the public site's
  files are not read by the window (`public_ok`), and show as text.

Everything is our own JavaScript, with no library, WebAssembly, `eval` or
inline script, so the public pages' content policy can take it as it is.

## A file open

An app opens a file in one place, `app/web/shared/file/file.js`, whatever kind
it is. Files does, a page's file opens there too, and so do a mail's
attachment and a file of the member's own repositories in Git.

- One bar everywhere: Back, the name, what the app itself does with the file,
  and Save. Under it is the kind's viewer with its own buttons.
- `kinds.js` is the one list of kinds and their viewers. A new viewer is a line
  there, and opens wherever a file does.
- An app hands over what can be had of the file: its text, the address of its
  bytes, what the app makes of a 3D file or a DWG, a way to save it. What it
  leaves out is not offered.
- What is drawn here has all the room (`fill` in `preview.js`), and the same
  limits as in Git and Mail.
- In Files the bytes come by address, a part at a time (`files_open.rs`;
  `app/tauri/src/opened.rs` for a page's file and for shapes).
- In Mail an attachment opens over the mail, from its View, with the message's
  other files a key away. Its bytes come by an address of their own that names
  the message and the place in it (`attachment_part` in `app/mail`), its text by
  `look`. A PDF can be read and saved there, not changed. A HEIC has no View.
- In Git the viewer stands in the file's page, under its branch and path, for all
  but what is read as text: that keeps its numbered lines. Its address names the
  repository, the commit and the path, so another version never answers there,
  and the files it names are of the same commit. `inapp.js` hands it to `git.js`:
  the public pages, which run the same `git.js`, have none. Two versions side by
  side stay `changed`'s. A file over 64 MB is not shown or saved there.
- In a shared space only text, code and Markdown open, and a table as its text.

| What could go wrong | What holds it | Test |
|---|---|---|
| a page's large file fills the memory | the read ends at 100 MB, 64 MB for shapes | `a_pages_file_too_large_ends_the_read` |
| an address outlives a lock | it carries the sitting's token, and shapes end at a lock | `nothing_is_read_or_drawn_without_this_sittings_address` |
| a file names an app's file, or one outside the person's | only the person's own names are looked up | `a_file_is_opened_by_this_sittings_address_a_part_at_a_time` |
| an attachment names the person's own files | only the files of its own message are looked up, and none for what the app makes of it | none |
| a large attachment fills the memory | a message is 25 MB at most (`message.rs`), and one attachment is held, until its last part is given | the bound: `tests/contract.rs` in `app/mail` |
| a key acts on the mail behind an open file | keys are the viewer's while one is open | `tests/window/states/mail.mjs` |
| a file moves to another commit while it is read or saved | the address and Save name the commit, and two versions are never put together | `a_repositorys_file_comes_in_parts_and_whole_of_one_version` |
| stepping through a folder leaves a row of programs running | the next file's shapes end the one before | none |

### An app that opens files

- Hand the viewer the file as `screens/files/view.js` does; the head of `file.js`
  lists what it takes. `stop()` it when the screen is left: only so many PDFs
  are held open. Ask `holds()` first where a PDF can be changed.
- Add the app to `app/web/shared/file` in `.github/units.py`, or its tests are
  not run when the shared part changes. Apps don't import each other
  (`test_web_layers.py`).
- The limits in this document stay. Another person's repository
  and an attachment are the most hostile files there are.
- A new address or action gets its line in `doortest.rs`, and each app a step in
  the walk for what it opens.
- STEP, .fg and DWG need the `commonty-shapes` program beside the app. Without it
  the window says so.

## Smooth on any machine

Turning a model must be smooth without a graphics card too, and the page is
never held for more than about 50 ms.

- The worker makes a light model of about 30 000 triangles of any larger one
  (`read/light.js`), and puts small parts together where they stand
  (`read/draw.js`): a call to the card costs about 1 ms when it is drawn in
  software, however little it draws.
- While the eye moves, the light one is drawn, and with fewer pixels when a
  picture takes more than 26 ms. At rest the whole is drawn 20 000 triangles
  at a time and shown when it is finished; a move drops it.
- Nothing is asked of the card until it has done what it was asked before (a
  fence), so its queue never makes the page wait.
- In a long commit at most six viewers are open: those near the window.
- A change's viewer is as high as the window. A file chosen in a pull request's
  list is brought to the top, and so is one whose name is pressed.
- Edges that would cover the faces are drawn faintly, and not while moving.

Measured on 2026-12-25 on a Ryzen 7 8745HX, headless Chrome drawing in
software at 1100 x 800, other builds running:

| file | first picture | read | turning | page held, turning |
|---|---|---|---|---|
| STL 26 KB | 51 ms | 106 ms | 60 a second | 14 ms |
| STL 62.6 MB, 1.25 million triangles | 603 ms | 1.0 s | 60 a second | under 12 ms |
| STL 50 MB, 1 million triangles with ribs | 523 ms | 0.9 s | 60 a second | 14 ms |
| 3MF, one part placed 6 500 times, 3.4 million triangles | 57 ms | 0.5 s | 60 a second | under 12 ms |
| 3MF, 9 990 parts | 405 ms | 0.6 s | 60 a second | 35 ms |

Pictures and tables on the same machine, the page held as they open:

| file | first picture | page held |
|---|---|---|
| CSV 58 MB, 1.4 million rows | 0.44 s | 6 ms |
| CSV 12.3 MB before and after, 300 000 rows | 0.43 s | 10 ms |
| PNG 23.8 MB, 4 000 x 3 000 | 0.28 s | 7 ms |
| SVG 2.1 MB, 40 000 shapes | 0.7 s | 39 ms |

All of them scroll, move and grow at 60 pictures a second.

Measured on 2026-12-26 on four shared processors of a cloud machine, headless
Chrome: an Excel file of 200 000 rows and 8 columns is shown in 2.9 s, an
OpenDocument text of 104 pages in 0.5 s. No task held the page for 50 ms.

A browser's first WebGL picture holds the page once, 30 to 120 ms in software.

## Types

| type | shown | change |
|---|---|---|
| STL, binary and text | parts by solid; no units in the file, taken as mm | before and after with one camera; one picture with what came and what went |
| 3MF | parts, names, colours, places, units | the same |
| PNG, JPEG, GIF, WebP, BMP, ICO | the picture, a moving one its first, an icon its largest | side by side, a divider between them, one faded over the other; all moved as one |
| AVIF, one still picture | the same, see-through parts too. One of several fields, of layers, cut or moving is not shown, and offered to be saved, as every file here that has no text and can't be drawn | the same |
| SVG | the same, sharp at every scale | the same |
| STEP, on Linux | faces with their colours, edges, and the assembly as a list to show or hide parts of | before and after, and one picture with what came and went |
| IGES (.igs, .iges) and Parasolid (.x_t, .x_b, .xmt_txt, .xmt_bin), on Linux | as a STEP file, by the same program: IGES' solids, and Parasolid's bodies where its assemblies put them. An IGES file of loose surfaces, which make no solid, says that it can't be drawn; so does a body that can't be read, counted where others can | the same |
| .fg, ForgeCAD's language | its solid, on Linux, as a STEP file's; and its text in colour, its parameters, the files it names as links | before and after, and one picture with what came and went; and its lines, as every text's |
| URDF | the robot at rest: each link by its boxes, cylinders, balls and meshes (STL, Collada) where its joints put it, a joint that can't be at nothing in the middle of where it can be; the links to show or hide. Meshes are files of the same repository at the same commit, found by path or by package; a link whose own shape can't be read is shown by the one it bumps into things with, else counted beside the size | the same |
| OBJ | its objects, or its groups where it names no object, to show or hide; faces of any outline; its materials' plain colours, from the .mtl files it names in the same repository at the same commit, no pictures on them. It has no units, so its size is said without one | the same |
| KiCad: .kicad_sch, .kicad_pcb, .kicad_sym, .kicad_mod | in KiCad's colours: a sheet with its frame and the sheets under it as links; a board's layers, each to show or hide, zones, pads with their nets, vias, holes; a library's symbols by name; a footprint. Letters are our own strokes, set as KiCad sets its own | before and after side by side; one over the other, what stayed grey, by whole item (a part, a track, a symbol) |
| Gerber (RS-274X, X2), a layer to a file | what is left of it after all that is drawn and wiped out, in the colour a board's layer has: macros, blocks, repeats, regions. The old ways that turn or invert a whole layer are refused | the same as KiCad's; more wiped out is less copper |
| Excellon: .drl, .xln, .exc | holes, slots and milling, by tool: its width and how many, each to show or hide | the same |
| DXF, as text | layers with their colours, those off in the file off here too; lines, bends, curves, hatching, blocks, dimensions, texts in our own strokes. What stands on a sheet of paper isn't shown, solids are counted beside the size | the same |
| DWG since AutoCAD 2000, on Linux | the model space, worked out by the same program that draws STEP files: layers with their colours, those off or frozen off here too, blocks, line types, hatching, dimensions, texts in strokes. Sheets of paper aren't shown, nor what hides other things (a wipeout); solids and pictures are counted beside the size. An older file says that it is one | the same, by entity |
| CSV, TSV | rows and columns; the first row names them. Lines of notes before it, begun with #, stand whole above the table | by cell, and rows and columns added or removed; the changed rows alone, or all |
| Excel (.xlsx, .xlsm) and OpenDocument (.ods) | the sheets as tabs; each cell as Excel shows it (days, money, percent, colours of its format), or in the words an .ods keeps; widths and heights, cells made one, rows and columns that stand still, plain looks, links, notes on cells (sheets-edit.md). A formula shows its result as last saved; none is worked out until the person changes the file. The person's own Excel files are changed too (sheets-edit.md). A number without room is shorter or ####, never cut. Charts are drawn over the cells (below). Pictures, an .ods file's comments, colours by value, macros and hidden sheets are left out and named beside the size | after or before, sheet by sheet; not marked what changed |
| Word (.docx, .docm) and OpenDocument (.odt) | pages one under the other: headings, looks of letters, lists with their numbers, tables, pictures, links, notes, what stands at the head and foot. A page ends where the document says so or where its program last ended one; where the file doesn't say, there are no page numbers. On a phone the words take the width there is. Text put in by tracked changes is shown, deleted text is left out; formulas, shapes, charts, comments and macros too, and named beside the size | after or before |

An overlay compares surfaces, not triangles: the same shape cut into other
triangles is no change.

## Charts in a spreadsheet

`read/chart.js` reads what a chart draws and from which cells, `read/plot.js` works
out its marks from that, with nothing of the page, and `sheets.js` paints them.

- Columns, bars, lines, areas, pies, rings and dots, side by side, one on the other or
  as shares of a whole, two kinds in one, a second axis; those in 3D are drawn flat.
  Radar, bubble, stock and surface charts, pies of a pie and the kinds Excel has had
  since 2016 are not drawn, and named beside the size, as is a sheet that is a chart.
- Its numbers are those its cells hold now, on whichever sheet, hidden ones too, so a
  changed cell changes it at once. What Excel last drew stands in where a cell can't be
  found: another file's, or a name's. Rows and columns that are hidden are left out, as
  in Excel, unless the chart says otherwise.
- A result out of date (`?`) and an error leave a gap; words count as 0.
- Colors are the file's; without any, its theme's in Excel's order. Its letters, the
  places a person gave its parts, trend lines, error bars and slices pulled out are
  not taken over, and days along an axis stand evenly.
- A bar or a point says its number under the pointer, or a tap. The chart lies over the
  cells under it, which can be reached by the keys.
- In the person's own Excel files one can be made, moved, sized and taken out
  ([sheets-edit.md](sheets-edit.md)).
- 200 charts to a sheet, 255 series and 100,000 numbers to a chart are the most.

## One way to read a file

A file must not be read in one way by our check and in another by what draws
it. So nothing that was only checked is drawn: a reader builds its own picture
of the file and that is drawn, and where the browser decodes something itself
(a PNG, an SVG) it is given bytes written or walked by the reader. A file that
could be read in two ways is refused, and its text is shown. This holds for
every type here.

An SVG is still drawn by the browser on the page's own thread, as no worker
can draw one: a stop comes between two slices, of at most 25 000 elements, not
inside one.

## STEP and .fg

A STEP file says how its surfaces run, not where its triangles are. ForgeCAD
(David's) works those out, in a program of its own beside the app, on Linux:
`commonty-shapes` (core/shapes/program). `core/shapes` starts it for one file,
hands the file over by a pipe and gets triangles, colours, names and places
back; the page's worker reads those as it reads any other file, and believes
none of it (`read/shapes.js`). Nothing is written to the disk.

Before it looks at a byte of the file the program shuts itself in
(`src/shut.rs`): 3 GiB of memory, 60 s of processor time, no file but the three
it was handed, and a list of the system's calls it may still make. None of
them opens a file or a connection, starts a program, signals the app or makes
memory that can be run. Where that can't be had it reads nothing, and the
picture isn't there: there is no weaker way.

The same program reads IGES and Parasolid, which it tells by what is in them, not
by their names.

A `.fg` file is a program that makes a part, and may read others: a part it
places, a STEP file, a font. What it names is read by Git, not by the program:
its strings are looked through for names, theirs in turn, and each is a plain
file of the same repository at the same commit, 300 of them at most and 64 MiB
together. So are the files in `materials/` and `vendors/` beside it, a
project's own, which no document names. They go over with the document, and
ForgeCAD finds them in a tree in memory, its only file system. What it then
builds is written as STEP, in the same program, and read as any other STEP
file. A document that doesn't build says why in
ForgeCAD's words, with its line. A drawing, a schematic or a board has no
solid, and is shown as its code alone; the code of the others is there while
the solid is made.

Elsewhere than on Linux, and where it can't be drawn, one line says why, with
the text under it.

`build.sh` is the one place that fetches, tries and builds it; every job that
makes the app for Linux calls it (.github/tests/test_shapes.py), and it fails on a
machine that can't shut the program in.
ForgeCAD's crates, 37 of them, come from one commit of its public repository
(`fetch.sh`, checked by git against the commit's hash; for Nix a fixed output),
with `forgecad.patch` put on them, which does three things. Its reader took a
STEP file's units from the first shape it met, and where that was a curve on a
surface, which has none, it lost the places of all parts. Its files are those
in memory. And its tables of press tooling and of shops' own limits stay out,
as nothing says they may be passed on: a document that needs one says so.
Its materials come along, with the source of every value, but for the numbers
for cutting them (`WITHOUT` in `fetch.sh`): some are whole tables of others'.
They are not in the workspace, so only who builds that program needs them. Were
the repository no longer public, the build says so.

Measured on 2026-12-25 on a Ryzen 7 8745HX, four threads:

| file | drawn in | memory |
|---|---|---|
| 604 of KiCad's 7 241 part models | all whole, the slowest 0.53 s | |
| a part of 9.0 MB | 0.21 s | 73 MB |
| a board of 6.5 MB with its parts | 0.08 s | 38 MB |

## Threats

A file is from anybody. Tests are in `tests/web/preview.test.mjs` (readers)
and `tests/window/previews.mjs` (a real browser).

| threat | what holds | test |
|---|---|---|
| a file made to crash or hang the page | read in a worker, ended after 20 s; any failure shows a line and the text | spoiled files of every kind; a damaged file shows its text |
| a file that asks for more memory than there is | 64 MiB a file, 256 MiB unpacked and counted as it comes out, 4 million triangles, 10 000 parts, 20 000 places; a size stated is never believed | damaged and hostile packages |
| limits got round by spreading or repeating | one budget for the whole file: over all files of a package, and a part counts each time it is placed; checked again where every reader's parts meet (`gathered`) | a part placed again and again; objects spread over many files |
| parts made of parts without end | depth 32, places counted | an object made of itself; ten to the thirtieth parts |
| XML that grows or fetches | no document type, no entities of a file's own, nothing is fetched | entities of a file's own mean nothing |
| a picture that unpacks to more than there is, or says two sizes | the whole of its structure is walked before it is decoded and what doesn't fit is refused; only what was walked is handed on; 64 million pixels for a file or a change; the size it came out as is checked again. AVIF says its size a second time in its own stream: both are read and must agree, a stream that could change it later is refused, and the browser is given a file of ours made of what was read | parts between parts, two sizes, sizes later on, frames larger than the whole, icons in icons, for each format |
| an SVG that runs, fetches or writes to the page | never put into the page, nor given to the browser: a new drawing is written from what was read, of known elements and attributes, and drawn as an image on a canvas | nothing of a script, handler, address or foreign name in what is written; none runs or fetches (window) |
| an SVG of a few elements that stand for billions, or that the browser reads otherwise than we do | the new drawing has names of our own, no rules and no text encoding to guess, so there is one way to read it; what isn't plain is refused. What it draws is counted, repeats and all: 150 000 elements, 200 deep, 10 MiB. It is drawn in slices, and stopped after 4 s of drawing | thirty ways to repeat, name, encode and nest; real drawings look the same made anew, to the pixel (window); one that takes for ever is stopped (window) |
| a table made to fill the page | 8 million cells, 2 000 columns, the first 500 000 rows; only the cells in view are on the page | limits; at most 1 300 cells on the page (window) |
| a drawing that stands for far more than it holds: a symbol placed again and again, a line of a billion dashes, a text without end | one budget for the file, 30 million points and 4 million shapes, a symbol counted each time it is placed and each time it is measured; nested 64 deep; a dash too fine is a line | limits are for the whole file, repeats and measuring too |
| a KiCad file read otherwise than KiCad would | brackets and quotes must close, one drawing and no more in a file, a number is a number; an item of a kind we don't know is left out and counted beside the size | a file that is not whole, or not what its name says; spoiled files |
| a Gerber file or a DXF of a few lines that stand for billions: blocks in blocks, a repeat of repeats, hatching as fine as dust | the same budget, and one for the steps of reading; 24 blocks deep in Gerber and 16 in DXF, 500 000 uses, 2 million lines of hatching | small files that ask for too much end soon (tests/web/drawings.test.mjs) |
| a Gerber or DXF file read otherwise than a board house or a CAD program would | a command or a number Gerber doesn't have refuses the file; what a DXF holds that isn't drawn is left out and counted beside the size | where things stand, by the point; spoiled files |
| a drawing that takes for ever to draw | drawn by its reader in slices of 24 ms, the page only moves the pictures; ended after 20 s without one | limits; a layer hidden while it draws (window) |
| a link out of the repository | only a path inside it, with a known ending, is a link | addresses, roots and too many steps up are none |
| a file that takes its reader over | the reader is given bytes, the file's name and a kind out of its own table, and is made of nothing but `read/`: no network, app, storage or other code in it; its calls to and from the page are counted by the page's audit | "a reader reaches nothing but the files it is made of"; a kind no reader is there for; `the_app_has_no_worker_of_its_own_unreviewed` |
| an answer that comes after its reader was ended | only the present reader is heard | a late answer draws nothing over the text |
| a reader that lives on after its picture, for more cells or a closer look | ended when the file is left, at the lock, and when an answer takes 20 s | nothing held after a lock or once left; a table that answers no more gives way (window) |
| a file that speaks through the sentence shown for it | each sentence is written out in the reader, none is put together (but for why a .fg isn't built, below) | why a file can't be shown is never in the file's own words |
| a STEP file that takes its reader over | the program that reads it has shut itself in before it reads: no file, network, other program or process | it can do nothing else (each tried from inside, core/shapes/program/tests/contained.rs) |
| a DWG file as either of these | the same program, shut in the same way; 2 million items, 4 million points, 64 MiB of answer | spoiled drawings end plainly (contained.rs), and what it says of them is read as a hostile file is (tests/web/drawings.test.mjs) |
| an IGES or Parasolid file as either of these | the same program, shut in the same way | spoiled files of both end plainly (core/shapes/program/tests/contained.rs) |
| a STEP file that never ends, or fills the memory | 20 s, 60 s of processor time, 3 GiB, one file at a time, 64 MiB in and out | its memory and its time end; one that goes on is ended (core/shapes/tests/contract.rs) |
| a .fg file that names files it should not see | Git reads what it names, never the program: a plain file, by a path inside the repository, at the same commit; a link is none | roots, links and too many steps up are none (core/shapes/tests/contract.rs, core/git/view/tests/view.rs, app/git/src/e2e_git.rs); a path that leads out is refused by the program too (contained.rs) |
| .fg files that name each other without end, or very many | each read once; 300 files, 3 000 names, 64 MiB | files that name the next for ever are refused (core/shapes/tests/contract.rs) |
| a URDF that names files it should not see | its reader asks the page for a mesh by paths inside the repository and no others; the page reads them as Git has them at that commit, and answers with bytes or none | a path from the root, out of the repository or with a scheme is none (tests/web/robots.test.mjs) |
| a URDF of a few lines that wants endless meshes, or one mesh at every size | 300 files, 128 MiB of them, 12 places to look for each; one budget of triangles, for every size a mesh is wanted in; joints that go round are refused | small files that ask for too much end soon (tests/web/robots.test.mjs) |
| an OBJ that names a materials file it should not see, or faces that take for ever to cut | the same paths as a URDF's, .mtl only, 8 files, 64 MiB; one budget for cutting faces, past which the model is refused | roots, schemes and paths that lead out ask for nothing; faces of 60 000 corners, and ones that cross themselves, end soon (tests/web/objs.test.mjs) |
| why a .fg isn't built, in words made of the file's own | 400 characters without control characters, set as text only | cut and cleaned (core/shapes/tests/contract.rs) |
| parts of an assembly drawn where they don't stand | one whose place can't be read is left out, and counted beside the size | a file of lost places, of one and of all (core/shapes/program/tests/contained.rs) |
| what that program writes, once taken over | read as a hostile file is, every number checked | what it can't be is refused; spoiled bytes are drawn or refused (tests/web/shapes.test.mjs) |
| its source changed under us | fetched by its commit, which git and Nix check | the build stops |
| a change of a 3D model too small to be drawn, or of its names or colours alone | "The same file" is said only of equal bytes. Else how fine the comparison was, and that only of closed surfaces that agree at every place and corner compared; a surface with openings has "No difference in shape found". Parts of another colour are marked, a changed name is said | a move below the limit, a pit too small to be drawn, an open surface, one face of another colour, a renamed part (tests/web/preview.test.mjs, tests/web/shapes.test.mjs, tests/window/previews.mjs) |
| a change made not to be seen: another value with the same short number | such a number only finds what may be the same; the same is said after comparing the whole of both. Past a budget of tries what stayed may be shown as changed, never the other way about | cells of one number, in a row, in a name, in every row (tests/web/pictures.test.mjs, tests/window/previews.mjs); items of a drawing all given one number, a letter of another script changed (tests/web/kicad.test.mjs) |
| a Word, Excel or OpenDocument file that runs or fetches: macros, a remote picture or template, a link to a script | nothing but the package's own files is read, macros never; the page is made of our own elements, with words set as text. Only http, https and mail addresses are links, and one that is pressed says where it leads, to be copied: it opens nothing | nothing is read from outside the package (tests/web/office.test.mjs); a link goes nowhere (window) |
| such a file that stands for far more than it holds: a row repeated a million times, a note called for again and again, tags in tags | one budget for the file: 5 million cells, a million blocks and runs, 40 million characters, repeats counted each time; tables 24 deep, tags 250; a style after itself ends | a small file that asks for too much ends soon (tests/web/office.test.mjs) |
| a sheet shown otherwise than Excel shows it | a cell out of its order or its row, two in one place, a number that is none refuse the file; a number's format we don't know is said beside the size | a sheet that says two things of one place is refused; numbers, days and hours as Excel writes them (tests/web/office.test.mjs) |
| a chart that is damaged, points at millions of cells, or shows other numbers than its cells | its file is read as a tree of 400,000 parts, 100 deep, at most; what it takes from cells has an end; a chart that can't be read is named and the cells are shown | damaged and odd ones end plainly, and a changed cell changes its bar (tests/web/office.test.mjs, tests/window/previews.mjs) |
| a file with a password, or from before 2007, taken for a damaged one | each has a sentence of its own | refused in words (tests/web/office.test.mjs) |
| a name that is markup | names are set as text only | the frame makes every element with the kit's `el` |
| numbers that are none, or without measure | such triangles are left out | what is not a number is left out |
| a file seen after the app is locked, or its repository gone | the app holds the file it hands over in pieces in the device's memory, for its sitting only, and not past its last piece or 10 s with nobody asking on; after a move, rename or delete of any repository it is read again; the page ends the reader, the picture and the element at the lock, and 1 s after the file is left | `a_file_in_pieces_is_not_held_past_a_lock`; nothing held after a lock, once left, or locked while it is read (tests/window/previews.mjs) |
| the graphics card lost, or none | 4 s for it to come back, then the text; none at all, the text | lost and back; without WebGL |

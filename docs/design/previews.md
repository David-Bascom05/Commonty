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

A browser's first WebGL picture holds the page once, 30 to 120 ms in software.

## Types

| type | shown | change |
|---|---|---|
| STL, binary and text | parts by solid; no units in the file, taken as mm | before and after with one camera; one picture with what came and what went |
| 3MF | parts, names, colours, places, units | the same |

An overlay compares surfaces, not triangles: the same shape cut into other
triangles is no change.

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
| a file that takes its reader over | the reader is given bytes and a kind out of its own table, and is made of nothing but `read/`: no network, app, storage or other code in it; its calls to and from the page are counted by the page's audit | "a reader reaches nothing but the files it is made of"; a kind no reader is there for; `the_app_has_no_worker_of_its_own_unreviewed` |
| an answer that comes after its reader was ended | only the present reader is heard | a late answer draws nothing over the text |
| a name that is markup | names are set as text only | the frame makes every element with the kit's `el` |
| numbers that are none, or without measure | such triangles are left out | what is not a number is left out |
| a file seen after the app is locked, or its repository gone | the app holds the file it hands over in pieces in the device's memory, for its sitting only, and not past its last piece or 10 s with nobody asking on; after a move, rename or delete of any repository it is read again; the page ends the reader, the picture and the element at the lock, and 1 s after the file is left | `a_file_in_pieces_is_not_held_past_a_lock`; nothing held after a lock, once left, or locked while it is read (tests/window/previews.mjs) |
| the graphics card lost, or none | 4 s for it to come back, then the text; none at all, the text | lost and back; without WebGL |

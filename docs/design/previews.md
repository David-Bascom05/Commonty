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
  one kept with Git LFS, at most 64 MiB.

Everything is our own JavaScript, with no library, WebAssembly, `eval` or
inline script, so the public pages' content policy can take it as it is.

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
| a name that is markup | names are set as text only | the frame makes every element with the kit's `el` |
| numbers that are none, or without measure | such triangles are left out | what is not a number is left out |
| the graphics card lost, or none | 4 s for it to come back, then the text; none at all, the text | lost and back; without WebGL |

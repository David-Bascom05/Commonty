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

## First version, later

First: cross-reference tables and streams, object streams, repair by scanning, Flate (with predictors), LZW,
ASCII85/Hex, RunLength and DCT; text with embedded TrueType, CFF and Type 1 fonts and the 14 standard fonts;
paths, colours, clipping, plain and JPEG pictures, simple transparency. Later: JBIG2, JPEG 2000, CCITT,
shadings, encryption with an empty password, forms.

## Fonts it carries

When a file names a standard font and does not embed it: Public Sans for the sans fonts, IBM Plex Mono for
Courier, and **Tinos** for Times (Regular, Bold, Italic, Bold Italic; SIL Open Font License 1.1, version
1.340 from Google Fonts, cut to the letters the standard encodings need: about 111 KB for the four).
`core/pdf/fonts/README.md` says where each file comes from, how it was cut, and holds the hashes. Symbol and
ZapfDingbats draw nothing, and leave a visible place, until a font for them is chosen. No other font is added
without asking.

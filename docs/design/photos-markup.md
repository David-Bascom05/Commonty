# Photos: Markup's new parts as built

The spec is in [photos.md](photos.md), "Markup: the spec". This is what of it is there, how, and
what is left.

## What is put on a photo

- **Words and stickers** are marks of the edit, in one order with the drawn ones. What they hold
  and how they look is `core/photos/pieces`, the same code and the same tools on the page
  (`pieces.js`) as in a collage. Their sizes are of the picture's width, so a crop
  does not change them.
- **Text** is typed on the photo as before. Given a font, a style or a second line, it becomes
  words with a style, where it stands.
- **A cover** is filled with a colour, or with what is round it: each side is read a few
  pixels away from the cover, evened out, and mixed by how near it is.
- **Cover text** (`covertext.js`, beside Cover) takes the phone numbers, mail addresses, addresses, other long numbers, codes
  and names read in the photo, shows a box on each, and covers those that stay ticked with a solid colour, as one step. Its
  places are of the saved edit, so they go along with what was turned since. Nothing is covered by itself.
- **Every mark** can be moved one further up or down, copied and locked. One that is moved lines
  up with the picture's middle and edges and with the other marks; Alt leaves it free.
- Turned, mirrored or straightened, the photo takes its stickers and words along. Words are
  never read backwards.
- The person's own stickers and emoji are kept as pictures of their own, so an edit does not
  depend on an emoji that is deleted later.

`core/photos/core/src/put.rs` keeps them in an edit, `core/photos/render/src/put.rs` draws them. The page
shows the device's drawing of each (`putbar.js`), and its sums are `put.js`.

## Cut-outs

What is selected in a photo (the Remove tab's tools) is kept as a sticker with its **Sticker** button: seen
first, with a white outline if wanted. It is cut from the original where this device draws it, at
most 1400 pixels long, and looks as the photo does in the editor: turned, cropped and coloured,
without what was drawn on it. Where the edge is mixed with what is behind, the thing's own nearest
colour is taken (`core/photos/render/src/cutout.rs`). A right click or a long press on a sticker of one's own takes it
out of the list; photos and collages that have it keep it.

Programs: `photos.cutout { id, selection, outline? }` with the permission to add, and
`commonty photos cutout <id> <selection>`.

## Programs and the command line

`photos.edit { marks: [...] }` puts marks on top of those there are. `{ marks: { set: [...] } }` takes the
place of all of them, so a cover goes only where a program says so. Each is
`{ kind, ... }`: `pen`, `arrow`, `rect`, `ellipse`, `text`, `blur`, `cover`, `words`, `sticker`. It answers the marks the
photo has then. `photos.stickers` lists the stickers and `photos.fonts` the fonts.

`commonty photos edit <id> --cover 0.1,0.2,0.3,0.05`, `--text`, `--sticker`, `--at`, and `--marks <file>` for
everything else.

## Threats, each with a test

- **What is covered can be worked back**: nothing under a cover is read to fill it, nor what
  another cover or a blur beside it hides. Two photos that differ only there come out the
  same, byte for byte (`render/tests/put.rs`). Covers are drawn before blurs, as a blur
  reads what is beside it.
- **An older version shows it**: the photo's entry has a solid cover in its place, as for a blur.
- **Turning or straightening uncovers it**: the cover grows to hold its turned corners.
- **A way out leaves it off**: a download, a program's picture, the TV and a collage that keeps the picture
  of a deleted photo all draw the same edit.
- **A sticker that is not on this device is left out without a word**: that is an error, and nothing
  is exported.
- **A sticker shows what is covered**: covers and blurs are in the cut-out too.
- **A sticker shows a Hidden photo**: a cut-out is listed only where its photo is seen: not while that is
  Hidden and Hidden is closed, never to a program then, and a program given some albums sees only those
  from their photos. When the Hidden photo is deleted for good, the sticker stays Hidden. One already put on
  another photo stays there, as the person put it there.
- **A program takes a cover off unseen**: marks are added, and removed only by `set`.

## Left

- **Shared albums** refer to the original, so what is hidden is not hidden there. Saving says so, and
  adding such a photo to an album asks first, as for a blur.
- **Finding numbers and addresses** to cover waits for the reading of text in photos. Its offer stands
  beside Cover's own controls: a line in `COVER_OFFERS` (`putbar.js`). Until then the person draws the cover.

# Photos: collages as built

The spec is in [photos.md](photos.md), "Collages: the spec". This is what of it is there,
what was measured, and what is left.

## The core

`core/photos/collage` holds what a collage is, arranges it, and draws its pages.
`core/photos/pieces` holds text and stickers, for
collages and Markup alike.

- **A collage** is pages with areas, and in them tiles: each names a photo of the library
  and which part of it shows. An area is a tree of lines, so dragging one never leaves a
  hole. Sizes are of the page's shorter side, so a page is the same at any size.
- **Arranging** cuts the page in two again and again, and changes the cuts for the better
  a few thousand times. It counts what is cut off each photo, how large the better ones
  are, and which colours meet. It may not cut a face it is told of; finding faces is not
  its work. What the person placed is not moved.
- **Templates** are `templates.json`, made by `templates.py`: areas, text, stickers and a
  background, for a wide, a square and a tall page.
- **Stickers** of the sets are shapes in `stickers.json`, drawn for Commonty.
- **A page comes out** as a picture or PDF from the same drawing. A printed page has 300
  dots to the inch, and its bleed.
- What a later version adds to a collage, a page or a piece is kept when this one saves it.

Its threats, each with a test: a template is read with an exact list of fields, so a link
or code in one is refused; a picture taken as a sticker is checked for its size before it
is read; a collage with numbers out of range is refused and not drawn.

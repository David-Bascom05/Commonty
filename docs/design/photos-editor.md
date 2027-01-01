# Photos: the editor, as built

What [photos.md](photos.md) asks for under Editing, Adjust and Programs and
services, as far as it is built: how, what was measured, and what is open.

## The places for a tool

- **An edit** (`core/photos/core/src/recipe.rs`) keeps each tool by its name with a
  version of its own (`tools.rs`, `TOOLS`). What this version does not know is kept as
  it came, not drawn, and said (`Recipe::newer`). A tool that `hides` something and
  cannot be drawn keeps the photo from being shown.
- **Drawing** (`core/photos/render/src/stages.rs`, `STAGES`): every stage works on the whole
  photo as taken, in linear light, in one order for the preview and the export. What is
  measured of the photo is measured on `See::small`. `drawn` (`edit.rs`) gives an edit's
  pixels, for a file, the deep zoom and a collage alike.
- **The page** (`app/web/screens/photos/tabs.js`, `TABS`): a tab is a file of its own.
- **Programs** (`core/photos/render/src/ask.rs`, `ASKS`): a tool by its name. `Seen` is what a tool
  may look at: the photo, a selection in it, a kept look, another photo, each only as far as
  the program reaches.

## `photos.edit`

`photos.edit { id, was?, preview?, <tool>: {...} }`: `was` is the number of the edit it is made
on (0: none), `preview` gives the picture and saves nothing. It has a permission of its own,
"Edit photos", beside "Read" and "Read and add". Each thousand edits of a program is asked
about. Tools draw on the library as it stood: however long one takes, nothing waits for it.

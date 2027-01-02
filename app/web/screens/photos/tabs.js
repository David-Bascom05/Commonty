// The editor's tabs, in their order (docs/design/photos.md, Editing). A tab of
// its own file is a line here: `open(ed)` is called once an editor and gives
//   tools()     what the strip under the photo shows, asked again after Undo
//   phone()     the same on a phone (editorphone.js): rows, what the tool in hand
//               has first and the tools to pick from last. Without it, `tools`
//   let()       put down what is in hand: a step back, a save or another tab follows
//   draw(g, b)  over the photo, on the page's pixels; `b` is where the photo stands
//   idle(e)     whether a press there is for moving the photo (without it: yes)
//   key(e)      whether it took the key
//   leave()     the editor is left
//   save(r)     of a video alone: makes the new one with the edits `r`, and gives
//               { id } of it, or null where it was stopped
// each but `tools` only where it is needed. `film: true` in its line: it takes a
// video too, which the editor then opens with such tabs alone. `ed` (editor.js) has the edit and
// the ways to change it: `ed.tool(name)`, `ed.use(name, settings, version)` while
// something is moved, `ed.done()` once it is a step.
// `ed.shows(img)` puts a picture where the photo stands, null the one as taken:
// for a video, whose tools the device does not draw while they are moved.
// The three without `open` are editor.js's own.
"use strict";

import { adjust } from "./adjust.js";
import { remove } from "./remove.js";
import { portrait } from "./portrait.js";

export const TABS = [
  { name: "Crop", icon: "crop" },
  { name: "Adjust", icon: "adjust", open: adjust },
  { name: "Filters", icon: "filters" },
  { name: "Portrait", icon: "person", open: portrait },
  { name: "Remove", icon: "eraser", open: remove },
  { name: "Markup", icon: "pen" },
];

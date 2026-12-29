// Which lines of a page a synced block has, and what is done to them there (synced.js)
"use strict";

import { behind, depths } from "../../shared/editor/nest.js";

// the lines below line `id`, as if they stood alone; null: there is no such line.
// `base`: how much deeper they really stand
export function within(blocks, id) {
  const i = blocks.findIndex((b) => b.id === id);
  if (i < 0 || blocks[i].type !== "synced") return null;
  const d = depths(blocks), base = d[i] + 1;
  return { base, blocks: blocks.slice(i + 1, behind(d, i)).map((b, n) => ({ ...b, depth: d[i + 1 + n] - base || undefined })) };
}

// an edit made in such an editor, as edits of the page the lines are in
export function inPage(edit, line, base) {
  const e = { ...edit };
  if (e.do === "set_prop" && e.key === "depth") e.value += base;
  if ((e.do === "add_block" || e.do === "move_block") && e.after === null) e.after = line;
  // (a line just made stands with the others before it is told how deep)
  return ["add_block", "split"].includes(e.do) ? [e, { do: "set_prop", block: e.new, key: "depth", value: base }] : [e];
}

// Cover text (docs/design/photos.md, Text in photos): the numbers, addresses
// and names read in the photo, each shown where it stands, and a solid box
// over those that stay ticked. Markup asks for it while Cover is in hand
// (putbar.js, COVER_OFFERS).
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/check.js";
import { adopt } from "../../kit/style.js";
import { invoke } from "../../app.js";
import { carried, left } from "./frame.js";
import { plain } from "./steps.js";

const COLOUR = "#1B2420"; // the one Cover's own Colour begins with
const WHAT = { phone: "Phone number", mail: "Mail address", address: "Address", number: "Number", code: "Code", name: "Name" };

adopt("ph-hides", `
.ph-cover-text { margin-left: 12px; }
.ph-hides { display: flex; align-items: center; gap: 12px; min-width: 0; max-width: 100%; }
.ph-hides-list { display: flex; gap: 16px; overflow-x: auto; padding: 6px 4px; white-space: nowrap; scrollbar-width: none; }
@media (max-width: 720px) { .ph-hides { flex-wrap: wrap; justify-content: center; row-gap: 4px; } .ph-hides-list { flex: 0 1 100%; } }
.ph-hides c-button, .ph-hides-list > * { flex: none; }
.ph-hide { position: absolute; z-index: 2; border: 2px dashed #fff; outline: 2px dashed rgba(15, 31, 51, .8); border-radius: 2px; }
.ph-hide.solid { border: 0; outline: 0; background: ${COLOUR}; }
`);

// The box that holds a part of a line, which may be turned: a little larger
// than its letters, as a box that ends on them shows their edges. `shape`:
// the picture's width by its height
export function where({ at, ends }, from, to, shape) {
  const [a, b] = [from > 0 ? ends[from - 1] : 0, ends[Math.min(to, ends.length) - 1] ?? 1];
  const mix = (p, q, k) => [p[0] + (q[0] - p[0]) * k, p[1] + (q[1] - p[1]) * k];
  const long = (p, q) => Math.hypot((q[0] - p[0]) * shape, q[1] - p[1]);
  const more = 0.12, along = (more * long(at[0], at[3])) / Math.max(1e-6, long(at[0], at[1]));
  const all = [a - along, b + along].flatMap((k) => { const top = mix(at[0], at[1], k), low = mix(at[3], at[2], k); return [mix(top, low, -more), mix(top, low, 1 + more)]; });
  const side = (n) => { const v = all.map((p) => Math.min(1, Math.max(0, p[n]))), least = Math.min(...v); return [least, Math.max(...v) - least]; };
  const [[x, w], [y, h]] = [side(0), side(1)];
  return { x, y, w, h };
}

/** What there is to cover: [{ kind, value, rect }], places in the photo as it was read */
export const hides = (lines, shape) => lines.flatMap((l) => (l.fits ?? []).filter((f) => WHAT[f.kind]).map((f) => ({ kind: f.kind, value: f.value, rect: where(l, f.from, f.to, shape) })));

// `ed`: the editor; `add(marks, from)`: they are on the photo, as one step
export async function offer({ ed, add }) {
  if (!ed.src) return null;
  const { lines, edit } = await invoke("photos", { action: { do: "words", id: ed.id, read: true } });
  // (the edit it was read in, without the marks drawn on it)
  const from = { ...plain(), ...edit, markup: [] }, seen = left(ed.src, from);
  const all = hides(lines ?? [], seen.w / seen.h);
  if (!all.length) return null;
  const button = el("c-button", { className: "ph-cover-text", label: "Cover text", icon: "text", size: "small", variant: "secondary", onclick: () => ask(button, all, from, ed, add) });
  return button;
}

// The row is theirs until it is done or another tool is taken: the photo stays in sight, with each box on it
function ask(button, all, from, ed, add) {
  const row = button.parentElement, frame = ed.stage.querySelector(".ph-ed-frame"), was = [...row.children];
  const marks = all.map((h) => ({ kind: "cover", rect: h.rect, color: COLOUR }));
  const boxes = marks.map(() => el("div", { className: "ph-hide solid" }));
  // where they stand in the photo as it is now
  const lay = () => carried(marks, ed.src, from, ed.recipe).forEach(({ rect: r }, i) => { boxes[i].style.cssText = `left:${r.x * 100}%;top:${r.y * 100}%;width:${r.w * 100}%;height:${r.h * 100}%`; });
  const go = el("c-button", { label: "Cover", size: "small", onclick: () => { const some = marks.filter((_, i) => ticks[i].checked); done(); add(some, from); } });
  const ticks = all.map((h, i) => el("c-check", { label: h.value, title: WHAT[h.kind], checked: true, onchange: () => { boxes[i].classList.toggle("solid", ticks[i].checked); go.disabled = !ticks.some((t) => t.checked); } }));
  const mine = el("div", { className: "ph-hides", role: "group", ariaLabel: "Cover text" }, el("div", { className: "ph-hides-list" }, ...ticks), go, el("c-button", { label: "Cancel", size: "small", variant: "secondary", onclick: () => done() }));
  const done = () => { row.replaceChildren(...was); ed.room(); };
  row.replaceChildren(mine);
  frame.append(...boxes);
  lay();
  ed.room();
  ticks[0].focus();
  const moved = new MutationObserver(lay), gone = new MutationObserver(() => {
    if (mine.isConnected) return;
    for (const m of [moved, gone]) m.disconnect();
    for (const b of boxes) b.remove();
  });
  moved.observe(frame, { attributes: true, attributeFilter: ["style"] });
  gone.observe(row, { childList: true });
}

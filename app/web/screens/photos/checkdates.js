// Check dates: the photos whose date is not to be believed, by why, each with
// what its name or the photos beside it say. Nothing is changed but by a press
// (docs/design/photos.md, Dates and places: the spec).
"use strict";

import "../../kit/button.js";
import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { go, invoke, fail } from "../../app.js";
import { correct, correctDates, counted } from "./dates.js";
import { full } from "./said.js";
import { tileUrl } from "./photos.js";

adopt("ph-doubt", `
.ph-doubt { display: flex; flex-direction: column; gap: 32px; padding-bottom: 96px; max-width: 760px; }
.ph-doubt-head { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; margin-bottom: 8px; }
.ph-doubt-head h2 { flex: 1 1 220px; margin: 0; font-size: var(--t-lg); }
.ph-doubt-row { display: flex; align-items: center; gap: 12px; padding: 8px 0; border-top: 1px solid var(--line); }
.ph-doubt-row .pic { width: 56px; height: 56px; flex: none; padding: 0; border: 0; border-radius: var(--r-sm); overflow: hidden; background: var(--line); cursor: pointer; }
.ph-doubt-row .pic:focus-visible { outline: 3px solid var(--focus); outline-offset: 2px; }
.ph-doubt-row .pic img { display: block; width: 100%; height: 100%; object-fit: cover; }
.ph-doubt-says { flex: 1; min-width: 0; font-size: var(--t-sm); overflow-wrap: anywhere; }
.ph-doubt-says > * { display: block; }
.ph-doubt-says .was { color: var(--ink-3); }
.ph-doubt-says .to { font-weight: 600; }
.ph-doubt-does { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 4px; }
.ph-doubt-more { margin-top: 12px; }
@media (max-width: 720px) { .ph-main:has(.ph-doubt) { padding-inline: 16px; } }
@media (max-width: 560px) { .ph-doubt-row { flex-wrap: wrap; } .ph-doubt-does { flex-basis: 100%; } }
`);

const WHY = { future: "In the future", firstDay: "A camera's first day", scan: "The day they were scanned", file: "Only the file's own date" };
const BY = { name: "from its name", beside: "from the photos beside it" };

// its list, and how many there are in `count`
export function checkDates(count) {
  const list = el("div", { className: "ph-doubt" });
  // how far each kind is shown, kept while they are mended
  const more = new Map();
  let asked = 0;
  const again = { done: () => { if (list.isConnected) load(); } };
  const set = async (b, ids, change, words) => {
    b.disabled = true;
    try { await correct(ids, change, words, { ...again, close: () => {} }); } catch (e) { fail(e); b.disabled = false; }
  };
  const button = (label, variant, press, title = null) => { const b = el("c-button", { label, size: "small", variant, title, onclick: () => press(b) }); return b; };
  const row = (r) => {
    const pic = el("button", { type: "button", className: "pic", ariaLabel: `Open ${r.name}`, onclick: () => go("photo", { id: r.id }) }); // a whole picture is the button: the kit has no tile
    if (r.tile) { const img = el("img", { alt: "", loading: "lazy", src: tileUrl(r.id) }); img.onerror = () => img.remove(); pic.append(img); }
    return el("div", { className: "ph-doubt-row" }, pic,
      el("div", { className: "ph-doubt-says" }, el("span", { text: r.name }), el("span", { className: "was", text: full(r.was) }),
        r.to ? el("span", { className: "to", text: `${full(r.to)}, ${BY[r.by]}` }) : null),
      el("div", { className: "ph-doubt-does" }, r.to ? button("Use", "secondary", (b) => set(b, [r.id], { proposed: true }, "Date changed on"), `Use ${full(r.to)}`) : null,
        button("Change", "quiet", () => correctDates([r.id], again)), button("It is right", "quiet", (b) => set(b, [r.id], { right: true }, "Date kept on"))));
  };
  const kind = (k) => {
    const rows = el("div", {}, ...k.rows.map(row)), left = () => k.ids.length - rows.childElementCount;
    const next = button("Show more", "secondary", async (b) => {
      b.disabled = true;
      try {
        const all = await ask(rows.childElementCount);
        rows.append(...(all.kinds.find((x) => x.why === k.why)?.rows ?? []).map(row));
        more.set(k.why, rows.childElementCount);
        next.hidden = left() <= 0;
      } catch (e) { fail(e); }
      b.disabled = false;
    });
    next.className = "ph-doubt-more";
    next.hidden = left() <= 0;
    const many = k.ids.length > 1;
    return el("section", { ariaLabel: WHY[k.why] }, el("div", { className: "ph-doubt-head" }, el("h2", { text: WHY[k.why] }),
      many && k.proposed.length ? button(`Use all ${k.proposed.length.toLocaleString()} found`, "primary", (b) => set(b, k.proposed, { proposed: true }, "Date changed on")) : null,
      many ? button("Change all", "secondary", () => correctDates(k.ids, again)) : null,
      many ? button("All are right", "quiet", (b) => set(b, k.ids, { right: true }, "Date kept on")) : null), rows, next);
  };
  const ask = (from = 0) => invoke("photos", { action: { do: "datesDoubted", rows: true, from } });
  const load = async () => {
    const n = ++asked;
    try {
      const all = await ask();
      // as far as it was shown
      for (const k of all.kinds) while (k.rows.length < Math.min(more.get(k.why) ?? 0, k.ids.length)) {
        const next = (await ask(k.rows.length)).kinds.find((x) => x.why === k.why)?.rows ?? [];
        if (!next.length) break;
        k.rows.push(...next);
      }
      if (n !== asked) return;
      count.textContent = all.count ? counted(all.count) : "";
      list.replaceChildren(...(all.count ? all.kinds.map(kind) : [el("p", { className: "ph-empty", text: "Every date looks right." })]));
    } catch (e) { if (n === asked) fail(e); }
  };
  load();
  return list;
}

// Getting photos in and out (docs/design/photos-everyday.md): what an empty
// library offers, and how far the backup is, said where one looks for it.
"use strict";

import "../../kit/button.js";
import { adopt } from "../../kit/style.js";
import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { onPhone } from "./phone.js";

adopt("photos-out", `
.ph-first { display: flex; flex-direction: column; justify-content: center; gap: var(--s3); width: min(320px, 100% - 32px); min-height: min(60vh, 420px); margin: 0 auto; }
.ph-going { display: inline-flex; align-items: center; gap: 6px; height: 36px; padding: 0 8px; border: 0; border-radius: var(--r-sm); background: none; color: var(--ink-3); font: 500 var(--t-sm) var(--sans); font-variant-numeric: tabular-nums; white-space: nowrap; cursor: pointer; }
.ph-going:hover { background: var(--picked); }
.ph-going[hidden] { display: none; }
.ph-going .part { display: none; }
@media (max-width: 720px) { .ph-going :is(.of, .n) { display: none; } .ph-going .part { display: inline; } }
`);

const ask = (action) => invoke("photos", { action });

// Nothing here yet: three ways in, and nothing else. `add` adds photos
export function firstRun(add) {
  const way = (label, glyph, onclick, first) => el("c-button", { label, icon: glyph, full: true, variant: first ? "primary" : "secondary", onclick });
  const more = way("Add photos", "plus", add, !onPhone()), from = way("Import from Google Photos", "download", () => go("photoImport"));
  // the folders are picked first, and then how it goes is shown
  const folder = async () => { try { await ask({ do: "backupAdd" }); go("photoSettings"); } catch (e) { fail(e); } };
  return el("div", { className: "ph-first" }, ...(onPhone() ? [way("Back up this phone", "phone", () => go("photoSettings"), true), from, more] : [more, from, way("Back up a folder", "folder", folder)]));
}

// How far a backup is: of a phone's gallery, or of what this computer's pass found
export function howFar(b) {
  if (!b.running) return null;
  const [done, total] = b.phone ? [b.there, b.total] : [b.done, b.total];
  return total && done < total ? { done, total } : null;
}

// In the timeline's head while a backup runs: how many of how many. A click
// opens Backup. Asked for once the first screen has drawn
export function going() {
  const n = el("span", { className: "n" }), part = el("span", { className: "part" }), at = el("button", { type: "button", className: "ph-going", hidden: true, onclick: () => go("photoSettings") }, // an icon and a word that changes: the kit's button is made anew for each
    icon("upload", 16), el("span", { className: "of", text: "Backing up" }), n, part);
  let again = 0, left = false;
  const look = () => ask({ do: "backupView" }).then((b) => {
    if (left) return;
    const far = howFar(b);
    at.hidden = !far;
    if (far) { n.textContent = `${far.done.toLocaleString()} of ${far.total.toLocaleString()}`; part.textContent = `${Math.floor((100 * far.done) / far.total)}%`; at.ariaLabel = `Backing up, ${n.textContent}`; }
    again = setTimeout(look, far ? 3000 : 20000);
  }, () => { if (!left) again = setTimeout(look, 20000); }); // Backup itself says what is wrong
  return { el: at, start() { again = setTimeout(look, 1500); }, leave() { left = true; clearTimeout(again); } };
}

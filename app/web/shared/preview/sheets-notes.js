// The notes on a sheet's cells (sheets.js): what one says is shown beside its
// cell, while the pointer is over it or the cell is chosen.
"use strict";

import { el } from "../../kit/dom.js";
import { host, place as beside } from "../../kit/layer.js";
import { adopt } from "../../kit/style.js";

const SOON = 250, STAYS = 200; // ms until it shows, and until it goes, so that the pointer can reach it

adopt("preview-notes", `
.pv-note { box-sizing: border-box; width: max-content; max-width: min(300px, calc(100vw - 16px)); max-height: 40vh; padding: var(--s2) var(--s3); font: var(--t-sm)/1.45 var(--sans); white-space: pre-wrap; overflow-wrap: anywhere; }
`);

/// `typing`: whether a cell is being typed in, or anything pulled: none shows then
export function noting({ over, view, typing }) {
  // `at`: [row, column] of the one shown; `kept`: it is that of the cell chosen, and stays
  let at = null, kept = false, soon = 0;
  const box = el("div", { className: "c-layer pv-note", role: "status" });
  // of cells made one, the first has it
  const of = (r, c) => { const m = view.sheet()?.merged.find((m) => r >= m[0] && r <= m[2] && c >= m[1] && c <= m[3]), [x, y] = m ?? [r, c]; return view.notes().find((n) => n[0] === x && n[1] === y); };
  const same = (n) => at?.[0] === n?.[0] && at?.[1] === n?.[1];
  function hide() { clearTimeout(soon); soon = 0; at = null; kept = false; box.remove(); removeEventListener("resize", place); }
  function show(n, stays) {
    clearTimeout(soon);
    soon = 0;
    if (same(n) && box.isConnected) { kept ||= stays; return; }
    at = [n[0], n[1]];
    kept = stays;
    // (said by a screen reader only if it is there before its words)
    box.textContent = "";
    host(over).append(box);
    addEventListener("resize", place);
    box.textContent = n[2];
    place();
  }
  function place() {
    if (!at) return;
    const s = view.sheet(), [r, c] = at, m = s?.merged.find((m) => m[0] === r && m[1] === c), end = m?.[3] ?? c;
    if (!s || !view.corner(r, end)) { hide(); return; }
    const b = over.getBoundingClientRect(), { x, y, w } = view.rect(r, c, r, end), right = b.left + x + w, top = b.top + y;
    if (right <= b.left || right > b.left + over.clientWidth + 1 || top >= b.top + over.clientHeight) { hide(); return; }
    // beside it, where it hides none of the cells above and below; under it where there is no room
    if (right + 6 + box.offsetWidth + 8 <= innerWidth) beside(box, { x: right + 6, y: top }, { gap: 0 });
    else beside(box, { getBoundingClientRect: () => ({ left: b.left + x, right, top, bottom: top + view.rect(r, c, m?.[2] ?? r, end).h, width: w }) }, { align: "end" });
  }
  const goes = () => { if (!at || kept || soon) return; soon = setTimeout(hide, STAYS); };
  over.addEventListener("pointermove", (e) => {
    if (e.pointerType === "touch" || !view.sheet()) return;
    const hit = e.buttons || typing() || e.target.closest?.(".chart") ? null : view.hit(e), n = hit && of(...hit);
    if (!n) { clearTimeout(soon); soon = 0; goes(); return; }
    if (same(n)) { clearTimeout(soon); soon = 0; return; }
    clearTimeout(soon);
    soon = setTimeout(() => show(n, false), SOON);
  });
  over.addEventListener("pointerleave", (e) => { if (e.relatedTarget === box) return; if (!at) { clearTimeout(soon); soon = 0; } goes(); });
  box.addEventListener("pointerenter", () => { clearTimeout(soon); soon = 0; });
  box.addEventListener("pointerleave", goes);
  // a sheet that is only read: a finger has nothing to hover with
  over.addEventListener("click", (e) => { const hit = view.sheet() && view.hit(e), n = hit && of(...hit); if (n && !typing()) show(n, true); else if (at) hide(); });
  over.addEventListener("keydown", (e) => { if (e.key === "Escape" && at) { e.preventDefault(); e.stopPropagation(); hide(); } }, true);
  return {
    of, place,
    /// the cell chosen, whose note stays while it is; without one: none shows
    shows(r, c) { const n = r === undefined ? null : of(r, c); if (n) show(n, true); else hide(); },
  };
}

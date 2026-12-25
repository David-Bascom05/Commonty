// Printing a PDF: its pages as pictures, on paper through the window's own
// print dialog. Nothing is written to a file on the way.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";

export const AT_ONCE = 50;   // pages in one go: each is a picture held until it is on paper
const SHARP = 200 / 72;      // pixels to a point, for few pages
const PIXELS = 100e6;        // of all of them together
const TOGETHER = 2;          // pictures asked for at once, so that the pages being read still come

let sheets = null;           // the pages last given to the printer
function clear() { sheets?.remove(); sheets = null; }
window.addEventListener("commonty-locked", clear);

// sizes: the pages' in points; picture(page, scale): the address of a page's picture; now: the page being
// read. Gives back { done }, to call when the PDF is left
export function printPages({ sizes, picture, now }) {
  let left = false;
  const wrong = el("div");
  const said = el("p", { className: "c-popup-text", role: "status" });
  const field = (label, value) => el("c-field", { label, inputmode: "numeric", value: String(value) });
  const first = Math.floor(now / AT_ONCE) * AT_ONCE;
  const [from, to] = [field("From page", first + 1), field("To page", Math.min(sizes.length, first + AT_ONCE))];
  const go = el("c-button", { label: "Print", variant: "primary", size: "tiny", onclick: chosen });
  const many = sizes.length > AT_ONCE;
  const range = el("div", { className: "pdfv-range" }, from, to);
  const p = popup({ title: "Print", className: "small", onclose: () => { left = true; },
    body: el("div", { className: "pdfv-ask" }, many ? range : null, many ? el("p", { className: "c-popup-text", text: `Up to ${AT_ONCE} pages at a time.` }) : null, said, wrong),
    foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "tiny", onclick: () => p.close() }), many ? go : null] });
  range.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); chosen(); } });
  if (!many) print(0, sizes.length);

  function chosen() {
    if (go.disabled) return;
    const [a, b] = [from, to].map((f) => Number(f.value.trim()));
    const is = (n) => Number.isInteger(n) && n >= 1 && n <= sizes.length;
    from.error = is(a) ? null : `A page from 1 to ${sizes.length}.`;
    to.error = !is(b) ? `A page from 1 to ${sizes.length}.` : !from.error && b < a ? "After the first page." : !from.error && b - a >= AT_ONCE ? `At most ${AT_ONCE} pages.` : null;
    if (from.error || to.error) { (from.error ? from : to).focus(); return; }
    print(a - 1, b);
  }

  async function print(a, b) {
    go.disabled = true;
    wrong.replaceChildren();
    clear();
    const pages = sizes.slice(a, b);
    const scale = Math.min(SHARP, Math.sqrt(PIXELS / pages.reduce((sum, s) => sum + s.w * s.h, 0)));
    const images = new Array(pages.length);
    let next = 0, there = 0;
    const tell = () => { said.textContent = `Getting page ${Math.min(there + 1, pages.length)} of ${pages.length} ready`; };
    tell();
    async function some() {
      while (!left && next < pages.length) {
        const k = next++;
        images[k] = el("img", { alt: `Page ${a + k + 1}`, src: picture(a + k, scale) });
        try { await images[k].decode(); } catch { throw new Error(`Page ${a + k + 1} could not be drawn, so nothing was printed.`); }
        there += 1;
        tell();
      }
    }
    try { await Promise.all(Array.from({ length: TOGETHER }, some)); } catch (e) {
      next = pages.length;
      said.textContent = "";
      go.disabled = false;
      if (!left) wrong.replaceChildren(el("c-notice", { tone: "warn", text: e.message }));
      return;
    }
    if (left) return;
    p.close();
    sheets = el("div", { className: "pdfv-print" }, images);
    document.body.append(sheets);
    // it can come back before the person has chosen a printer: the pages stay for it
    window.print();
  }
  // left: a printer already chosen still has a moment to take the pages
  return { done: () => { p.close(); const mine = sheets; if (mine) setTimeout(() => { if (sheets === mine) clear(); }, 10000); } };
}

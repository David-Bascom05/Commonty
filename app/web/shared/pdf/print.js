// Printing a PDF: its pages as pictures, on paper through the window's own
// print dialog. Nothing is written to a file on the way.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { parts, scale } from "./parts.js";

const UNASKED = 50;          // pages that are printed without asking which
const TOGETHER = 2;          // pictures asked for at once, so that the pages being read still come

let sheets = null;           // the pages last given to the printer
function clear() { sheets?.remove(); sheets = null; }
window.addEventListener("commonty-locked", clear);

// sizes: the pages' in points; picture(page, scale): the address of a page's picture. Gives back { done }, to
// call when the PDF is left
export function printPages({ sizes, picture }) {
  let left = false;
  const wrong = el("div");
  const said = el("p", { className: "c-popup-text", role: "status" });
  const field = (label, value) => el("c-field", { label, inputmode: "numeric", value: String(value) });
  const [from, to] = [field("From page", 1), field("To page", sizes.length)];
  const go = el("c-button", { label: "Print", variant: "primary", size: "tiny", hidden: sizes.length <= UNASKED, onclick: () => rest ? print() : chosen() });
  const many = sizes.length > UNASKED;
  let rest = null;           // the parts still to print, once the first has gone
  const range = el("div", { className: "pdfv-range" }, from, to);
  const ask = el("div", { className: "pdfv-ask" }, range, said, wrong);
  const p = popup({ title: "Print", className: "small", onclose: () => { left = true; }, body: ask,
    foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "tiny", onclick: () => p.close() }), go] });
  range.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); chosen(); } });
  range.addEventListener("input", foretell);
  if (many) foretell();
  else {
    range.remove();
    rest = parts(sizes, 0, sizes.length);
    print();
  }

  // [from, up to], or what is wrong with them
  function asked() {
    const [a, b] = [from, to].map((f) => Number(f.value.trim()));
    const is = (n) => Number.isInteger(n) && n >= 1 && n <= sizes.length;
    return { a: a - 1, b, from: is(a) ? null : `A page from 1 to ${sizes.length}.`, to: !is(b) ? `A page from 1 to ${sizes.length}.` : is(a) && b < a ? "After the first page." : null };
  }
  function foretell() {
    const it = asked(), n = it.from || it.to ? 1 : parts(sizes, it.a, it.b).length;
    said.textContent = n > 1 ? `So many pages go to the printer in ${n} parts, one after another.` : "";
  }
  function chosen() {
    if (go.disabled) return;
    const it = asked();
    from.error = it.from;
    to.error = it.to;
    if (it.from || it.to) { (it.from ? from : to).focus(); return; }
    rest = parts(sizes, it.a, it.b);
    print();
  }

  async function print() {
    const [a, b] = rest[0];
    go.disabled = true;
    wrong.replaceChildren();
    clear();
    const pages = sizes.slice(a, b);
    const sharp = scale(pages);
    const images = new Array(pages.length);
    let next = 0, there = 0;
    const tell = () => { said.textContent = `Getting page ${Math.min(there + 1, pages.length)} of ${pages.length} ready`; };
    tell();
    async function some() {
      while (!left && next < pages.length) {
        const k = next++;
        images[k] = el("img", { alt: `Page ${a + k + 1}`, src: picture(a + k, sharp) });
        try { await images[k].decode(); } catch { throw new Error(`Page ${a + k + 1} could not be drawn, so ${a ? "these pages were not" : "nothing was"} printed.`); }
        there += 1;
        tell();
      }
    }
    try { await Promise.all(Array.from({ length: TOGETHER }, some)); } catch (e) {
      next = pages.length;
      said.textContent = "";
      go.disabled = go.hidden = false;
      // which pages can be chosen again, unless some are printed
      if (range.isConnected) rest = null;
      if (!left) wrong.replaceChildren(el("c-notice", { failure: e }));
      return;
    }
    if (left) return;
    rest = rest.slice(1);
    if (rest.length) {
      range.remove();
      const [c, d] = rest[0];
      said.textContent = `Pages ${a + 1} to ${b} went to the printer. Go on when they are printed.`;
      go.label = c + 1 === d ? `Print page ${d}` : `Print pages ${c + 1} to ${d}`;
      go.disabled = go.hidden = false;
    } else p.close();
    sheets = el("div", { className: "pdfv-print" }, images);
    document.body.append(sheets);
    // it can come back before the person has chosen a printer: the pages stay for it
    window.print();
  }
  // left: a printer already chosen still has a moment to take the pages
  return { done: () => { p.close(); const mine = sheets; if (mine) setTimeout(() => { if (sheets === mine) clear(); }, 10000); } };
}

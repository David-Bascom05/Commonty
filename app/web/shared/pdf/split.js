// A PDF split into several: so many pages each, or one for each main line of
// its contents list. Each is a file of its own beside the original, which
// stays as it is.
//
//   splitPdf({ ask, count, headings, onDone })
//
// - count: how many pages it has; headings: its contents list, as { do: "contents" } gives it
// - onDone(says): so many are saved
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { byHeadings, byPages } from "./parts.js";

const MOST = 200;          // files made at once

export function splitPdf({ ask, count, headings, onDone }) {
  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const titled = byHeadings(headings, count);
  const how = titled.length < 2 ? null : el("c-choice", { cols: 1, value: "pages", options: [
    { value: "pages", label: "By number of pages", line: "Each PDF has as many pages as you say." },
    { value: "contents", label: "By the contents list", line: "Each main line of it becomes a PDF with its name." }] });
  const each = el("c-field", { label: "Pages in each", inputmode: "numeric", value: "1" });
  const looks = el("p", { className: "c-popup-text", role: "status" });
  const wrong = el("div");
  const splits = button("Split", split, "primary");
  let gone = false;
  const p = popup({ title: "Split into several PDFs", className: "small", onclose: () => { gone = true; },
    body: el("div", { className: "pdfv-ask" }, how, each, looks, wrong), foot: [button("Cancel", () => p.close()), splits] });

  function parts() {
    if (how?.value === "contents") return titled;
    const n = /^[0-9]{1,6}$/.test(each.value.trim()) ? Number(each.value) : 0;
    return n >= 1 && n < count ? byPages(n, count) : null;
  }
  function show() {
    each.hidden = how?.value === "contents";
    each.error = "";
    const n = parts()?.length;
    looks.textContent = !n ? "" : `${n} PDFs are saved beside the original, which stays as it is.`;
  }
  each.addEventListener("input", show);
  each.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); split(); } });
  how?.addEventListener("change", show);
  show();

  async function split() {
    if (splits.disabled) return;
    const all = parts();
    if (!all) { each.error = `Type a number from 1 to ${count - 1}.`; each.focus(); return; }
    if (all.length > MOST) { wrong.replaceChildren(el("c-notice", { text: `That makes ${all.length} PDFs. Up to ${MOST} are made at a time.` })); return; }
    splits.disabled = true;
    wrong.replaceChildren();
    let made = 0, signed = false;
    // closed meanwhile, it stops after the one being saved, and says what there is
    const says = () => `${made} ${made === 1 ? "PDF is" : "PDFs are"} saved beside the original.${signed ? " They no longer match the signature." : ""}`;
    try {
      for (const { from, to, called } of all) {
        if (gone) { if (made) onDone(`Stopped. ${says()}`); return; }
        looks.textContent = `Saving ${made + 1} of ${all.length}…`;
        const pages = Array.from({ length: to - from }, (_, i) => ({ page: from + i, turn: 0 }));
        signed = (await ask({ do: "extract", pages, ...(called ? { called } : {}) })).signed;
        made += 1;
      }
      if (!gone) p.close();
      onDone(says());
    } catch (e) {
      if (gone) { if (made) onDone(`Stopped. ${says()}`); return; }
      splits.disabled = false;
      show();
      wrong.replaceChildren(el("c-notice", { failure: `${made ? `${says()} The next one is not saved.` : "Not saved."} ${String(e)}` }));
    }
  }
}

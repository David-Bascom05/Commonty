// A PDF split into several: so many pages each, so many megabytes at most, or
// one for each main line of its contents list. Each is a file of its own beside the original, which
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
  const how = el("c-choice", { cols: 1, value: "pages", options: [
    { value: "pages", label: "By number of pages", line: "Each PDF has as many pages as you say." },
    { value: "size", label: "By file size", line: "Each PDF has as many pages as fit, such as for a mail." },
    titled.length < 2 ? null : { value: "contents", label: "By the contents list", line: "Each main line of it becomes a PDF with its name." }].filter(Boolean) });
  const each = el("c-field", { label: "Pages in each", inputmode: "numeric", value: "1" });
  const large = el("c-field", { label: "Megabytes in each at most", inputmode: "decimal", value: "10" });
  const looks = el("p", { className: "c-popup-text", role: "status" });
  const wrong = el("div");
  const splits = button("Split", split, "primary");
  let gone = false;
  const p = popup({ title: "Split into several PDFs", className: "small", onclose: () => { gone = true; },
    body: el("div", { className: "pdfv-ask" }, how, each, large, looks, wrong), foot: [button("Cancel", () => p.close()), splits] });

  const most = () => { const s = large.value.trim().replace(",", "."); return /^[0-9]{1,5}([.][0-9]{1,3})?$/.test(s) && Number(s) >= 0.01 ? Math.round(Number(s) * 1e6) : 0; };
  // by size they are known only once each is measured
  function parts() {
    if (how.value === "contents") return titled;
    if (how.value === "size") return null;
    const n = /^[0-9]{1,6}$/.test(each.value.trim()) ? Number(each.value) : 0;
    return n >= 1 && n < count ? byPages(n, count) : null;
  }
  function show() {
    each.hidden = how.value !== "pages";
    large.hidden = how.value !== "size";
    each.error = large.error = "";
    const n = parts()?.length;
    looks.textContent = !n ? "" : `${n} PDFs are saved beside the original, which stays as it is.`;
  }
  for (const f of [each, large]) f.addEventListener("input", show);
  for (const f of [each, large]) f.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); split(); } });
  how.addEventListener("change", show);
  show();

  async function split() {
    if (splits.disabled) return;
    let all = parts(), over = 0;
    if (how.value === "size") {
      if (!most()) { large.error = "Type a size, such as 10 or 2.5."; large.focus(); return; }
      splits.disabled = true;
      wrong.replaceChildren();
      looks.textContent = "Working out the parts…";
      try {
        all = await ask({ do: "parts", most: most(), parts: MOST + 1 });
      } catch (e) {
        if (!gone) wrong.replaceChildren(el("c-notice", { failure: `Not split. ${String(e)}` }));
        return;
      } finally { splits.disabled = false; show(); }
      if (gone) return;
      if (all.length === 1) { wrong.replaceChildren(el("c-notice", { text: "This PDF is no larger than that already." })); return; }
      over = all.filter((p) => p.bytes > most()).length;
    }
    if (!all) { each.error = `Type a number from 1 to ${count - 1}.`; each.focus(); return; }
    if (all.length > MOST) { wrong.replaceChildren(el("c-notice", { text: `That makes ${how.value === "size" ? "more than " + MOST : all.length} PDFs. Up to ${MOST} are made at a time.` })); return; }
    splits.disabled = true;
    wrong.replaceChildren();
    let made = 0, signed = false;
    // closed meanwhile, it stops after the one being saved, and says what there is
    const says = () => `${made} ${made === 1 ? "PDF is" : "PDFs are"} saved beside the original.${signed ? " They no longer match the signature." : ""}${over ? ` ${over === 1 ? "One is" : `${over} are`} larger: a page alone takes more.` : ""}`;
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

// Between PDFs and pictures.
//
//   pagesAsPictures({ ask, count, at, onDone })   pages of the open PDF, each saved as a picture beside it
//     - count: how many pages it has; at: the page being read, from 0; onDone(says): so many are saved
//   pdfOfPictures({ call, names, onDone })        pictures of Files made into a PDF, a page each
//     - call(action): the way to the shell's `pdf` command; onDone(name): the PDF is there
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/choice.js";

const MOST = 500;          // pictures made at once
const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
const whole = (f) => /^[0-9]{1,6}$/.test(f.value.trim()) ? Number(f.value) : 0;

export function pagesAsPictures({ ask, count, at, onDone }) {
  const from = el("c-field", { label: "From page", inputmode: "numeric", value: String(count > 1 ? at + 1 : 1) });
  const to = el("c-field", { label: "To page", inputmode: "numeric", value: String(count > 1 ? at + 1 : 1) });
  const range = count > 1 ? el("div", { className: "pdfv-range" }, from, to) : null;
  const kind = el("c-choice", { cols: 1, value: "png", ariaLabel: "Kind of picture", options: [
    { value: "png", label: "PNG", line: "Text and lines stay sharp." },
    { value: "jpeg", label: "JPEG", line: "Smaller files, best for photos and scans." }] });
  const fine = el("c-choice", { cols: 1, value: "150", ariaLabel: "Sharpness", options: [
    { value: "150", label: "For a screen", line: "150 dots per inch" },
    { value: "300", label: "For paper", line: "300 dots per inch" }] });
  const looks = el("p", { className: "c-popup-text", role: "status" });
  const wrong = el("div");
  const saves = button("Save", save, "primary");
  let gone = false;
  const p = popup({ title: "Save pages as pictures", className: "small", onclose: () => { gone = true; },
    body: el("div", { className: "pdfv-ask" }, range,
      el("b", { text: "Kind of picture" }), kind, el("b", { text: "Sharpness" }), fine, looks, wrong), foot: [button("Cancel", () => p.close()), saves] });
  range?.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); save(); } });
  range?.addEventListener("input", () => { from.error = to.error = ""; });

  async function save() {
    if (saves.disabled) return;
    const [a, b] = [whole(from), whole(to)];
    if (!(a >= 1 && a <= count)) { from.error = `Type a page from 1 to ${count}.`; from.focus(); return; }
    if (!(b >= a && b <= count)) { to.error = `Type a page from ${a} to ${count}.`; to.focus(); return; }
    if (b - a >= MOST) { to.error = `Up to ${MOST} pages at a time.`; to.focus(); return; }
    saves.disabled = true;
    wrong.replaceChildren();
    let made = 0, name = "";
    const says = () => made === 1 ? `Saved as “${name}”, beside the PDF.` : `${made} pictures are saved beside the PDF.`;
    try {
      for (let page = a - 1; page < b; page++) {
        // closed meanwhile, it stops after the one being saved
        if (gone) { if (made) onDone(`Stopped. ${says()}`); return; }
        looks.textContent = `Saving ${made + 1} of ${b - a + 1}…`;
        ({ name } = await ask({ do: "asPicture", page, dots: Number(fine.value), jpeg: kind.value === "jpeg" }));
        made += 1;
      }
      if (!gone) p.close();
      onDone(says());
    } catch (e) {
      if (gone) { if (made) onDone(`Stopped. ${says()}`); return; }
      saves.disabled = false;
      looks.textContent = "";
      wrong.replaceChildren(el("c-notice", { failure: `${made ? `${says()} The next one is not saved.` : "Not saved."} ${String(e)}` }));
    }
  }
}

export function pdfOfPictures({ call, names, onDone }) {
  const wrong = el("div");
  const makes = button("Make", make, "primary");
  const p = popup({ title: "Make a PDF", className: "small", body: el("div", { className: "pdfv-ask" },
    el("p", { className: "c-popup-text", text: names.length === 1 ? "The PDF has this picture as its page. The picture stays as it is." : `The PDF has a page for each of the ${names.length} pictures, in the order of the list. The pictures stay as they are.` }), wrong),
  foot: [button("Cancel", () => p.close()), makes] });

  async function make() {
    if (makes.disabled) return;
    makes.disabled = true;
    makes.label = "Making…";
    wrong.replaceChildren();
    try {
      const { name } = await call({ do: "album", names });
      p.close();
      onDone(name);
    } catch (e) {
      makes.disabled = false;
      makes.label = "Make";
      wrong.replaceChildren(el("c-notice", { failure: `Not made. ${String(e)}` }));
    }
  }
}

// The same done to several PDFs picked in Files: a smaller copy of each, one
// that opens with a password, or one with a watermark. Each is saved beside its
// original, which stays as it is.
//
//   changePdfs({ call, names, onDone })
//     - call(action): the way to the shell's `pdf` command; onDone(says): so many copies are saved
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { passwordFields } from "./password.js";
import "../../kit/choice.js";

const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
const last = (name) => name.split("/").at(-1);

export function changePdfs({ call, names, onDone }) {
  const what = el("c-choice", { cols: 1, value: "smaller", ariaLabel: "What is done to them", options: [
    { value: "smaller", label: "Make them smaller", line: "Photos keep fewer dots; text and lines stay as they are." },
    { value: "locked", label: "Lock them with a password", line: "The copies open only with it. Commonty does not keep it." },
    { value: "watermark", label: "Put a watermark on them", line: "Large pale words across every page." }] });
  const low = el("c-check", { label: "As small as possible: photos are soft on paper" });
  const fields = passwordFields(save);
  const words = el("c-field", { label: "Words", placeholder: "Draft", maxlength: 60 });
  const parts = { smaller: el("div", { className: "pdfv-ask" }, low), locked: el("div", { className: "pdfv-ask", hidden: true }, ...fields.body), watermark: el("div", { className: "pdfv-ask", hidden: true }, words) };
  const looks = el("p", { className: "c-popup-text", role: "status" });
  const wrong = el("div");
  const saves = button("Save", save, "primary");
  const cancels = button("Cancel", () => p.close());
  let gone = false;
  const p = popup({ title: "Change several PDFs", className: "small", onclose: () => { gone = true; fields.clear(); }, body: el("div", { className: "pdfv-ask" },
    el("p", { className: "c-popup-text", text: `Each of the ${names.length} PDFs gets a copy beside it. The originals stay as they are.` }), what, ...Object.values(parts), looks, wrong), foot: [cancels, saves] });
  what.addEventListener("change", (e) => { for (const [k, part] of Object.entries(parts)) part.hidden = k !== e.detail; });
  words.addEventListener("input", () => { words.error = ""; });
  words.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); save(); } });

  function asked() {
    if (what.value === "smaller") return { low: low.checked };
    if (what.value === "locked") { const password = fields.read(); return password === null ? null : { password }; }
    if (!words.value.trim()) { words.error = "Type the words."; words.focus(); return null; }
    return { text: words.value.trim() };
  }

  async function save() {
    if (saves.disabled) return;
    const more = asked();
    if (!more) return;
    const act = { do: "each", what: what.value, ...more };
    saves.disabled = true;
    what.hidden = true;
    for (const part of Object.values(parts)) part.hidden = true;
    fields.clear();
    // each for itself: one that cannot be changed holds up none of the others
    const not = [];
    let made = 0, signed = 0;
    for (const [i, name] of names.entries()) {
      // closed meanwhile, it stops after the one being saved
      if (gone) break;
      looks.textContent = `Saving ${i + 1} of ${names.length}…`;
      try { signed += (await call({ ...act, name })).signed ? 1 : 0; made += 1; } catch (e) { not.push([name, String(e)]); }
    }
    const says = `${made === 1 ? "One copy is saved beside its original." : `${made} copies are saved beside their originals.`}${signed ? ` ${signed === 1 ? "One no longer matches its signature." : `${signed} no longer match their signatures.`}` : ""}`;
    if (gone || !not.length) { if (made) onDone(gone && made + not.length < names.length ? `Stopped. ${says}` : says); if (!gone) p.close(); return; }
    looks.textContent = made ? says : "Nothing is saved.";
    wrong.replaceChildren(...not.map(([name, why]) => el("c-notice", { failure: `“${last(name)}”: ${why}` })));
    saves.hidden = true;
    cancels.label = "Close";
  }
  return p;
}

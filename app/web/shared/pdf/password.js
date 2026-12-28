// A copy of a PDF that opens with a password. The PDF itself stays as it is, so
// that a password one forgets takes nothing with it. What is typed goes to the
// shell once and is kept nowhere.
//
//   lockCopy({ ask, onSaved })   onSaved({ name, signed }): the copy is there
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { strength } from "../../kit/strength.js";

const MOST = 127;          // bytes, as the format has it

export function lockCopy({ ask, onSaved }) {
  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const field = el("c-field", { label: "Password", type: "password", autocomplete: "new-password" });
  const again = el("c-field", { label: "The password again", type: "password", autocomplete: "new-password" });
  const meter = el("c-meter", { hidden: true });
  const wrong = el("div");
  const locks = button("Save", save, "primary");
  field.addEventListener("input", () => {
    field.error = again.error = "";
    const s = strength(field.value);
    meter.hidden = !s;
    if (s) meter.update({ percent: s.percent, tone: s.tone, text: s.word });
  });
  again.addEventListener("input", () => { again.error = ""; });
  for (const f of [field, again]) f.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); if (f === field) again.focus(); else save(); } });
  const p = popup({ title: "Save with a password", className: "small", onclose: () => { field.value = again.value = ""; },
    body: el("div", { className: "pdfv-ask" }, el("p", { className: "c-popup-text", text: "A copy is saved beside the original, and opens only with this password. Commonty does not keep it: if it is forgotten, no one can open the copy. The original stays as it is." }), field, meter, again, wrong),
    foot: [button("Cancel", () => p.close()), locks] });
  field.focus();

  async function save() {
    // spelt as the viewer spells one when it opens a file
    const password = field.value.normalize("NFKC");
    if (locks.disabled) return;
    if (!password) { field.error = "Type a password."; field.focus(); return; }
    if (new TextEncoder().encode(password).length > MOST) { field.error = "This password is too long."; field.focus(); return; }
    if (again.value.normalize("NFKC") !== password) { again.error = "The two are not the same."; again.focus(); return; }
    locks.disabled = true;
    wrong.replaceChildren();
    try {
      const saved = await ask({ do: "lock", password });
      p.close();
      onSaved(saved);
    } catch (e) {
      locks.disabled = false;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
  }
  return p;
}

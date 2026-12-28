// What a PDF says of itself: its title, author, subject and keywords, to be
// changed; and what it carries that its pages do not show, with a copy
// without all of that.
//
//   pdfDetails({ ask, had, onSaved, onCopy })
//
// - had: { said: [title, author, subject, keywords], by: [program, program], files, scripts }
// - onSaved({ session, pages, beside }, says): the PDF is saved with them
// - onCopy({ name, signed }): the copy is there
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";

const NAMES = ["Title", "Author", "Subject", "Keywords"];
const of = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;

export function pdfDetails({ ask, had, onSaved, onCopy }) {
  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const fields = NAMES.map((label, i) => el("c-field", { label, value: had.said[i], maxlength: 1000 }));
  const saves = button("Save", save, "primary");
  const bares = button("Save a copy without them", bare);
  const wrong = el("div");
  const by = [...new Set(had.by.filter(Boolean))].join(", ");
  const holds = [had.files ? of(had.files, "attached file") : "", had.scripts ? of(had.scripts, "script") : ""].filter(Boolean).join(" and ");
  const p = popup({ title: "Details", className: "small", body: el("div", { className: "pdfv-ask" }, fields,
    by ? el("p", { className: "c-popup-text", text: `Made with ${by}.` }) : null,
    el("p", { className: "c-popup-text", text: `${holds ? `This PDF also holds ${holds}. ` : ""}A copy can be saved without these details, attached files, scripts and what else its pages do not show. Comments stay.` }),
    el("div", {}, bares), wrong), foot: [button("Cancel", () => p.close()), saves] });
  for (const f of fields) f.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); save(); } });

  async function run(how, then) {
    if (saves.disabled) return;
    saves.disabled = bares.disabled = true;
    wrong.replaceChildren();
    try {
      const got = await how();
      p.close();
      then(got);
    } catch (e) {
      saves.disabled = bares.disabled = false;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
  }
  function save() {
    const said = fields.map((f) => f.value.trim());
    if (said.every((s, i) => s === had.said[i])) { p.close(); return; }
    run(() => ask({ do: "save", details: said }), (got) => onSaved(got, "The details are saved."));
  }
  function bare() { run(() => ask({ do: "bared" }), onCopy); }
}

// The files attached to a PDF: seen, saved out of it, put in and taken out.
// None of them is opened from here.
//
//   attachedFiles({ ask, had, onSaved, onTaken })
//
// - had: [{ name, about, size, page }], size and page null when there is none
// - onSaved({ session, pages, beside }, says): the PDF is saved with one more or one less; `ask` is then of the new one
// - onTaken({ name }): one of them is in Files, beside the PDF
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/row.js";
import { chooseFile } from "./add.js";

const sized = (n) => n < 1000 ? `${n} bytes` : n < 1e6 ? `${Math.round(n / 1000)} KB` : `${(n / 1e6).toFixed(1)} MB`;

export function attachedFiles({ ask, had, onSaved, onTaken }) {
  const list = el("div", { className: "pdfv-pdfs" });
  const wrong = el("div", { className: "pdfv-refused" });
  const adds = el("c-button", { label: "Attach a file", variant: "secondary", size: "tiny", onclick: () => {
    if (!busy) chooseFile(ask, (got) => { if (open) show(got.files); onSaved(got, `“${last(got.name)}” is attached.`); });
  } });
  let busy = false, open = true;
  const p = popup({ title: "Attached files", body: [wrong, list], foot: [adds], onclose: () => { open = false; } });
  const last = (name) => name.slice(name.lastIndexOf("/") + 1);

  async function run(why, how) {
    if (busy) return;
    busy = adds.disabled = true;
    wrong.replaceChildren();
    try { await how(); }
    catch (e) { wrong.replaceChildren(el("c-notice", { failure: `${why} ${String(e)}` })); }
    finally { busy = adds.disabled = false; }
  }
  function show(files) {
    list.replaceChildren(...files.map((f, n) => el("c-row", { icon: "file", title: f.name || "A file without a name",
      meta: [f.size === null ? "" : sized(f.size), f.page === null ? "" : `on page ${f.page + 1}`, f.about === f.name ? "" : f.about].filter(Boolean).join(" · "),
      action2: "Save", onaction2: () => run("Not saved.", async () => { const got = await ask({ do: "attachment", n }); p.close(); onTaken(got); }),
      action: "Remove", danger: true, confirm: "Remove it from this PDF?",
      onaction: () => run("Not removed.", async () => { const got = await ask({ do: "detach", n }); show(got.files); onSaved(got, `“${f.name}” is removed.`); }) })));
    if (!files.length) list.replaceChildren(el("p", { className: "pdfv-said", text: "No file is attached to this PDF." }));
  }
  show(had);
}

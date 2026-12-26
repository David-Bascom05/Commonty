// Another of the person's PDFs chosen, for its pages.
//
//   choosePdf(ask, onadd)  ->  the popup
//
// - ask(action): the viewer's way to the `pdf` command
// - onadd({ name, session, pages, signed }): it is open, under a session of its own
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/row.js";
import { rows } from "../../kit/rows.js";

export function choosePdf(ask, onadd) {
  let names = null;
  let open = true;
  const find = el("c-field", { label: "Search your PDFs", placeholder: "Search your PDFs", bare: true, oninput: () => show() });
  const wrong = el("div", { className: "pdfv-wrong" });
  const list = el("div", { className: "pdfv-pdfs" });
  const p = popup({ title: "Add a PDF", body: [find, wrong, list], onclose: () => { open = false; } });

  function show() {
    const q = find.value.trim().toLowerCase();
    const hits = (names ?? []).filter((n) => n.toLowerCase().includes(q));
    if (!hits.length) { rows(list, [], () => null); list.replaceChildren(el("p", { className: "pdfv-said", text: names ? "No PDF by that name" : "Looking…" })); return; }
    rows(list, hits, (n) => {
      const at = n.lastIndexOf("/") + 1;
      return el("c-row", { icon: "file", title: n.slice(at), meta: n.slice(0, Math.max(0, at - 1)), action: "Add", dataset: { id: n }, onaction: () => add(n) });
    });
  }

  async function add(name) {
    wrong.replaceChildren();
    try {
      const got = await ask({ do: "add", name });
      // closed meanwhile: it is not wanted any more
      if (!open) { ask({ do: "close", session: got.session }).catch(() => {}); return; } // it goes at a lock anyway
      p.close();
      onadd({ ...got, name });
    } catch (e) { wrong.replaceChildren(el("c-notice", { failure: e })); }
  }

  show();
  ask({ do: "addable" }).then((all) => { names = all; show(); }, (e) => { list.replaceChildren(); wrong.replaceChildren(el("c-notice", { failure: e })); });
  return p;
}

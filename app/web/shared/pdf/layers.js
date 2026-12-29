// The layers of a PDF, shown and hidden. A tick acts at once on the pages behind, and on what the search finds and
// what is printed. The file changes only when the person saves it so.
//
//   pdfLayers({ ask, had, saves, onLook, onSaved })
//
// - had: { layers: [{ name, depth, id, on, locked }], other }: id null for a heading; `other`: not as the file has them
// - saves: whether this PDF can be changed from here
// - onLook(): the pages are to be drawn anew
// - onSaved({ session, pages, beside }, says)
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/check.js";

const DEEPEST = 6;   // how far a line is moved in at most

export function pdfLayers({ ask, had, saves, onLook, onSaved }) {
  let busy = false;
  const list = el("div", { className: "pdfv-layers" });
  const wrong = el("div", { className: "pdfv-refused" });
  const back = el("c-button", { label: "As in the file", variant: "secondary", size: "small", onclick: () => turn({ layer: null }) });
  const keep = el("c-button", { label: "Save", variant: "primary", size: "small", hidden: !saves, onclick: save });
  const p = popup({ title: "Layers", body: [wrong, el("p", { className: "pdfv-said", text: saves ? "What you tick shows until you close the PDF. Save, to have it open like this every time." : "What you tick shows until you close the PDF." }), list], foot: [back, keep] });

  function show({ layers, other }) {
    back.disabled = keep.disabled = !other;
    const focus = list.contains(document.activeElement) ? [...list.children].findIndex((l) => l.contains(document.activeElement)) : -1;
    list.replaceChildren(...layers.map(({ name, depth, id, on, locked }, n) => {
      const line = id === null ? el("b", { text: name })
        : el("c-check", { label: name || `Layer ${n + 1}`, checked: on, disabled: locked, line: locked ? "This PDF does not let it be switched" : "", onchange: (e) => turn({ layer: id, on: e.detail }) });
      line.style.marginInlineStart = `${Math.min(depth, DEEPEST) * 20}px`;
      return line;
    }));
    if (focus >= 0) list.children[focus]?.focus?.();
  }
  let last = had;
  async function run(why, how) {
    if (busy) { show(last); return; }
    busy = true;
    wrong.replaceChildren();
    try { await how(); }
    catch (e) { show(last); wrong.replaceChildren(el("c-notice", { failure: `${why} ${String(e)}` })); }
    finally { busy = false; }
  }
  const turn = (what) => run("Not changed.", async () => { last = await ask({ do: "layer", ...what }); show(last); onLook(); });
  function save() {
    run("Not saved.", async () => { const got = await ask({ do: "save", layers: true }); p.close(); onSaved(got, "The PDF opens with these layers from now on."); });
  }
  show(had);
}

// A copy of a PDF for the printer, with several pages on a sheet, or as a
// booklet. The PDF itself stays as it is.
//
//   sheetCopy({ ask, onSaved })   onSaved({ name, signed }): the copy is there
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/choice.js";

export function sheetCopy({ ask, onSaved }) {
  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const how = el("c-choice", { cols: 1, value: "2", options: [
    ...["2", "4", "6", "9"].map((n) => ({ value: n, label: `${n} pages on a sheet` })),
    { value: "0", label: "Booklet", line: "Print it on both sides, turned on the short edge, then fold the sheets in the middle." }] });
  const wrong = el("div");
  const makes = button("Save", make, "primary");
  const p = popup({ title: "Several pages on a sheet", className: "small",
    body: el("div", { className: "pdfv-ask" }, el("p", { className: "c-popup-text", text: "A copy to print is saved beside the original. Marks and answers are printed; links and comments stay behind." }), how, wrong),
    foot: [button("Cancel", () => p.close()), makes] });

  async function make() {
    if (makes.disabled) return;
    makes.disabled = true;
    makes.label = "Saving…";
    wrong.replaceChildren();
    try {
      const saved = await ask({ do: "sheets", each: Number(how.value) });
      p.close();
      onSaved(saved);
    } catch (e) {
      makes.disabled = false;
      makes.label = "Save";
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
  }
  return p;
}

// A copy of a PDF that takes less room, as for a mail: its photos keep fewer
// dots. The PDF itself stays as it is.
//
//   lightCopy({ ask, onSaved })   onSaved({ name, signed, sizes }): the copy is there
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/choice.js";

const mb = (n) => n < 1e6 ? `${Math.max(1, Math.round(n / 1000))} KB` : `${(n / 1e6).toFixed(1)} MB`;

export function lightCopy({ ask, onSaved }) {
  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const how = el("c-choice", { cols: 1, value: "good", options: [
    { value: "good", label: "For screen and paper", line: "Photos stay sharp when printed." },
    { value: "low", label: "As small as possible", line: "Photos are fine on a screen, and soft on paper." }] });
  const wrong = el("div");
  const makes = button("Save", make, "primary");
  const p = popup({ title: "Save a smaller copy", className: "small",
    body: el("div", { className: "pdfv-ask" }, el("p", { className: "c-popup-text", text: "A copy is saved beside the original. Only photos lose detail; text and lines stay as they are." }), how, wrong),
    foot: [button("Cancel", () => p.close()), makes] });

  async function make() {
    if (makes.disabled) return;
    makes.disabled = true;
    makes.label = "Saving…";
    wrong.replaceChildren();
    try {
      const saved = await ask({ do: "lighter", low: how.value === "low" });
      p.close();
      onSaved({ ...saved, sizes: `${mb(saved.now)} in place of ${mb(saved.was)}` });
    } catch (e) {
      makes.disabled = false;
      makes.label = "Save";
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
  }
  return p;
}

// How long Trash keeps photos, chosen in Trash itself
// (docs/design/photos-everyday.md). When they go is the store's to say.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, toast, fail } from "../../app.js";

const ask = (action) => invoke("photos", { action });
const said = (d) => (d === 365 ? "1 year" : d === 1 ? "1 day" : `${d} days`);

export function trashDays() {
  const pick = el("c-select", { id: "trash-days", label: "Keep photos in Trash for", bare: true, size: "small", hidden: true, options: [] });
  let kept = 0;
  // nothing is chosen until this device has said what is set
  ask({ do: "trashKept" }).then((k) => {
    kept = k.days;
    pick.update({ options: [...new Set([7, 30, 90, 365, kept])].sort((a, b) => a - b).map((d) => ({ value: String(d), label: `Kept ${said(d)}` })), value: String(kept) });
    pick.hidden = false;
  }, fail);
  pick.addEventListener("change", async (e) => {
    const days = Number(e.detail);
    if (!days) return;
    try { await ask({ do: "trashDays", days }); kept = days; toast("Saved"); } catch (x) { pick.value = String(kept); fail(x); }
  });
  return pick;
}

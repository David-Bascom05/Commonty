// The model that knows where a thing ends, in Photos' Settings: a larger one is
// slower and a little better. Only sizes this device has the memory for are
// offered, and the choice is this device's own (photos_select.rs)
"use strict";

import { el } from "../../kit/dom.js";

const NAMES = { tiny: "Quick", base: "Better", large: "Best" };

/** What the line under the choice says of a state, "" for nothing */
export const told = (s) => s.getting ? `Downloading, ${Math.floor(Math.min(1, s.got / Math.max(1, s.size)) * 100)} %` : s.ready ? "" : "Not downloaded yet";

export function selectModel({ card, ask, fail }) {
  const pick = el("c-select", { label: "Model for selecting", bare: true, size: "small" }), line = el("p", { role: "status", className: "ph-looked" });
  const at = card("Selecting", el("div", { className: "ph-line ph-model" }, el("span", { text: "Model for selecting" }), pick), line);
  at.classList.add("wide");
  at.hidden = true;
  let now = null, later = 0;
  const show = (s) => {
    now = s;
    at.hidden = !s.offered;
    if (at.hidden) return;
    const all = s.sizes.map((z) => ({ value: z.name, label: `${NAMES[z.name] ?? z.name}, ${Math.round(z.size / 1e6)} MB` }));
    // (not under an open list)
    if (JSON.stringify(all) !== JSON.stringify(pick.options)) pick.options = all;
    if (pick.value !== s.chosen) pick.value = s.chosen;
    line.textContent = told(s);
    line.hidden = !line.textContent;
    clearTimeout(later);
    if (s.getting) later = setTimeout(() => at.isConnected && read(), 1000);
  };
  const read = () => ask({ do: "selectModel" }).then(show, fail);
  pick.addEventListener("change", async (e) => {
    pick.disabled = true;
    try { show(await ask({ do: "selectChoose", size: e.detail })); } catch (x) { if (now) pick.value = now.chosen; fail(x); }
    pick.disabled = false;
  });
  return { card: at, read };
}

// The model that tells faces apart, in Photos' settings
// (docs/design/photos-people.md): one of Commonty's or a file of one's own,
// and how far it is. What is said of people stays with any of them
"use strict";

import { el } from "../../kit/dom.js";
import { size } from "../../app.js";

const OWN = "own";
const percent = (got, all) => `${Math.floor(Math.min(1, got / Math.max(1, all)) * 100)} %`;

/** What the line under the choice says of a state (photos_people_model.rs), "" for nothing */
export function told(s) {
  const own = s.models.find((m) => m.id === s.chosen)?.own;
  if (!s.looks) return "Another device looks for people. This one shows them.";
  if (s.getting) return `Downloading, ${percent(s.getting.got, s.getting.size)}`;
  if (s.wifi) return "Waiting for Wi-Fi";
  if (s.failed) return s.failed;
  if (!s.here) return own ? "This file is on another device" : "Not downloaded yet";
  return s.seen < s.of ? `${s.seen.toLocaleString()} of ${s.of.toLocaleString()} photos looked at` : "";
}

export function peopleModel({ card, ask, fail }) {
  const pick = el("c-select", { label: "Model", bare: true, size: "small", dataset: { of: "faces" } }), line = el("p", { role: "status", className: "ph-looked" });
  const at = card("People", el("div", { className: "ph-line ph-model" }, el("span", { text: "Model for faces" }), pick), line);
  at.classList.add("wide");
  at.hidden = true;
  let now = null, later = 0;
  const show = (s) => {
    now = s;
    at.hidden = !s.on;
    const all = [...s.models.map((m) => ({ value: m.id, label: m.size ? `${m.name}, ${size(m.size)}` : m.name })), ...(s.own ? [{ value: OWN, label: "Your own file…" }] : [])];
    // (not under an open list)
    if (JSON.stringify(all) !== JSON.stringify(pick.options)) pick.options = all;
    if (pick.value !== s.chosen) pick.value = s.chosen;
    line.textContent = told(s);
    line.hidden = !line.textContent;
    clearTimeout(later);
    if (s.on && (s.getting || s.seen < s.of)) later = setTimeout(() => at.isConnected && read(), s.getting ? 1000 : 10_000);
  };
  const read = () => ask({ do: "peopleModel" }).then(show, fail);
  pick.addEventListener("change", async (e) => {
    const id = e.detail;
    pick.disabled = true;
    if (id === OWN) { line.hidden = false; line.textContent = "Checking the file"; }
    try { show((await ask(id === OWN ? { do: "peopleModelGive" } : { do: "peopleModelChoose", model: id })) ?? now); } catch (x) { show(now); fail(x); }
    pick.disabled = false;
    pick.value = now.chosen;
  });
  return { card: at, read };
}

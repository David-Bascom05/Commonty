// What of the person's photos goes into the family library by itself
// (docs/design/photos.md): off until they choose, from a day on or from
// albums of theirs, with how many go in said before they say yes.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import "../../kit/button.js";
import "../../kit/choice.js";
import "../../kit/field.js";
import "../../kit/toggle.js";
import { invoke, fail, toast, when } from "../../app.js";

const two = (n) => String(n).padStart(2, "0");
const dayOf = (secs) => { const d = new Date(secs * 1000); return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`; };
const startOf = (day) => { const t = new Date(`${day}T00:00:00`).getTime(); return Number.isFinite(t) ? Math.floor(t / 1000) : null; };

/** what is chosen now, in a few words for the library's page */
export const words = (g) => (!g.on ? "New photos don't go in by themselves" : g.since !== null ? `Yours go in by themselves from ${when(g.since, false)}`
  : `Yours go in by themselves from ${g.albums.length} ${g.albums.length === 1 ? "album" : "albums"}`);

/** how many go in, in words; `of`: { count, blurred } */
export const many = ({ count, blurred }) => [count ? `${count.toLocaleString()} ${count === 1 ? "photo goes" : "photos go"} in now.` : "No photo goes in now.",
  blurred ? `${blurred.toLocaleString()} with a blur ${blurred === 1 ? "stays" : "stay"} out.` : "", "Hidden photos never go in."].filter(Boolean).join(" ");

/** `changed(now)` is told what was chosen */
export async function giving(album, changed) {
  const ask = (what, more) => invoke("photos", { action: { do: what, album, ...more } });
  let g, mine;
  try { [g, mine] = await Promise.all([ask("sharedGiving"), invoke("photos", { action: { do: "albums" } })]); } catch (e) { fail(e); return; }
  let way = g.albums.length ? "albums" : "day", asked = 0;
  const picked = new Set(g.albums.filter((id) => mine.some((a) => a.id === id)));
  const day = el("c-field", { label: "Taken on or after", type: "date", value: dayOf(g.since ?? Date.now() / 1000), required: true });
  const albums = el("div", { className: "ph-folders" }, ...mine.map((a) => el("div", { className: "ph-line" }, el("span", { text: a.name }), el("small", { className: "ph-status", text: a.count.toLocaleString() }),
    el("c-toggle", { label: a.name, checked: picked.has(a.id), onchange: (e) => { if (e.detail) picked.add(a.id); else picked.delete(a.id); count(); } }))));
  const ways = el("c-choice", { options: [{ value: "day", label: "All from a day" }, { value: "albums", label: "Only from albums", disabled: !mine.length }], value: way, onchange: (e) => { way = e.detail; draw(); } });
  const say = el("p", { className: "ph-status", role: "status" });
  const yes = el("c-button", { label: g.on ? "Save" : "Turn on", disabled: true, onclick: () => set({ on: true, ...what() }) });
  const off = g.on ? el("c-button", { label: "Turn off", variant: "secondary", onclick: () => set({ on: false }) }) : null;
  const what = () => { if (way === "albums") return picked.size ? { albums: [...picked] } : null; const since = startOf(day.value); return since === null ? null : { since }; };
  // the number is that of what is on the screen, or there is no yes to press
  async function count() {
    const turn = ++asked, now = what();
    yes.disabled = true;
    say.textContent = now ? "" : way === "albums" ? "Choose an album." : "Choose a day.";
    if (!now) return;
    try {
      const n = await ask("sharedGivingWould", now);
      if (turn !== asked) return;
      say.textContent = many(n);
      yes.disabled = false;
    } catch (e) { if (turn === asked) fail(e); }
  }
  async function set(more) {
    yes.busy = true;
    try {
      changed(await ask("sharedGivingSet", more));
      box.close();
      toast(more.on ? "Your photos go in by themselves" : "No more photos go in by themselves");
    } catch (e) { fail(e); }
    yes.busy = false;
  }
  function draw() {
    day.hidden = way !== "day";
    albums.hidden = way !== "albums";
    count();
  }
  day.addEventListener("input", count);
  const body = el("div", { className: "ph-giving" }, ways, day, albums, say);
  const box = popup({ title: "Your photos in the family library", body, foot: el("div", { className: "ph-tools" }, off, yes) });
  draw();
}

// Export: the library, an album, a year or what was selected, as zips in a
// folder (docs/design/photos-export.md). The device does it and goes on by
// itself (photos_export.rs): this asks what, and shows how far it is
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/pin.js";
import "../../kit/select.js";
import "../../kit/toggle.js";

const GB = 1e9;
const SIZES = [[2 * GB, "2 GB"], [4 * GB, "4 GB"], [10 * GB, "10 GB"], [50 * GB, "50 GB"], [0, "One zip"]];
const size = (n) => (n >= GB ? `${(n / GB).toFixed(1)} GB` : `${Math.max(1, Math.round(n / 1e6))} MB`);
const photos = (n) => `${n.toLocaleString()} ${n === 1 ? "photo" : "photos"}`;

// what "album:x" or "year:2026" of the list asks for
export const scope = (v, ids) => (v === "picked" ? { ids } : v.startsWith("album:") ? { album: v.slice(6) } : v.startsWith("year:") ? { year: Number(v.slice(5)) } : {});

// how it ended, or how far it is, in a line
export function told(st) {
  const of = `${st.done.toLocaleString()} of ${photos(st.total)}`;
  if (st.running) return of;
  if (!st.over) return `${st.stage || "Stopped"}, ${of}`;
  return `${st.written.toLocaleString()} of ${photos(st.total)} exported and read back`;
}

// `ask(action, pin)` asks the device. The cards, `start` when the app is
// ready, `leave` when the page is left
export function exporting({ ask, fail, ids }) {
  const select = (label, options, value, onchange) => el("c-select", { label, bare: true, size: "small", options, value, onchange });
  const line = (label, ...more) => el("div", { className: "ph-line" }, el("span", { text: label }), ...more);
  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "small", onclick });
  const toggle = (label, onchange) => el("c-toggle", { label, checked: false, onchange });
  const chosen = { what: ids?.length ? "picked" : "all", size: 4 * GB, folder: null };
  const what = el("span", { className: "ph-what" }), count = el("p", { className: "ph-status ph-where" }), folder = el("span", { className: "ph-picked", text: "None" });
  const folders = toggle("Photos in a folder for each album"), people = toggle("Names of people"), pin = el("c-pin", { label: "Device PIN", hidden: true });
  const hidden = toggle("Hidden photos", (e) => { pin.hidden = !e.detail; if (e.detail) pin.focus(); });
  const peopleLine = line("Names of people", people);
  peopleLine.hidden = true;
  const go = el("c-button", { label: "Export", variant: "primary", disabled: true, onclick: async () => {
    try {
      await ask({ do: "exportStart", ...scope(chosen.what, ids), size: chosen.size, folders: folders.checked, hidden: hidden.checked, people: people.checked }, hidden.checked ? pin.value : null);
      hidden.checked = false;
      pin.hidden = true;
      refresh();
    } catch (e) { fail(e); } finally { pin.value = ""; }
  } });
  const card = (title, ...body) => el("section", { className: "ph-card ph-export wide" }, el("h2", { text: title }), ...body);
  const choose = card("What to export", line("Photos", what), count,
    line("Folder", folder, button("Choose", () => ask({ do: "exportPick" }).then((r) => { if (r.folder) { chosen.folder = folder.textContent = folder.title = r.folder; able(); } }, fail))),
    line("Size of a zip", select("Size of a zip", SIZES.map(([value, label]) => ({ value: String(value), label })), String(chosen.size), (e) => { chosen.size = Number(e.detail); })),
    line("Photos in a folder for each album", folders), peopleLine, line("Hidden photos", hidden), pin,
    el("p", { className: "ph-status", text: "The zips are not encrypted." }),
    el("div", { className: "ph-tools" }, go));
  choose.hidden = true;
  let some = 0;
  const able = () => { go.disabled = !some || !chosen.folder; };
  const look = async () => {
    try {
      const l = await ask({ do: "exportLook", ...scope(chosen.what, ids) });
      some = l.photos;
      count.textContent = `${photos(l.photos)}, ${size(l.bytes)}`;
      peopleLine.hidden = !l.people;
      if (!what.firstChild) {
        what.append(select("Photos", [...(ids?.length ? [{ value: "picked", label: `${photos(ids.length)} selected` }] : []), { value: "all", label: "All photos" },
          ...(l.albums.length ? [{ title: "Albums", options: l.albums.map((a) => ({ value: `album:${a.id}`, label: a.name })) }] : []),
          ...(l.years.length ? [{ title: "Years", options: l.years.map((y) => ({ value: `year:${y}`, label: String(y) })) }] : [])], chosen.what, (e) => { chosen.what = e.detail; look(); }));
      }
      able();
    } catch (e) { fail(e); }
  };

  const title = el("h2"), bar = el("progress", { className: "ph-progress", max: 1, value: 0 }), status = el("p", { className: "ph-status", role: "status" }), where = el("p", { className: "ph-status ph-where" });
  const missing = el("ul", { className: "ph-failures" }), tools = el("div", { className: "ph-tools" });
  const run = el("section", { className: "ph-card ph-export wide", hidden: true }, title, bar, status, where, missing, tools);
  let again = 0, left = false, looked = false, acts = "";
  const act = (what) => () => ask({ do: what }).then(show, fail);
  const show = (st) => {
    clearTimeout(again);
    if (left) return;
    run.hidden = !st.there;
    choose.hidden = Boolean(st.there && !st.over);
    if (!choose.hidden && !looked) { looked = true; look(); }
    if (!st.there) return;
    title.textContent = st.over ? "Last export" : "Exporting";
    bar.hidden = st.over;
    bar.max = Math.max(1, st.total);
    bar.value = st.done;
    status.textContent = told(st);
    where.textContent = st.folder;
    const names = st.missing.map((m) => el("li", { text: `${m.file}: ${m.why}` }));
    missing.replaceChildren(...(st.missed ? [el("li", { text: `${photos(st.missed)} could not be read` })] : []), ...(st.gone ? [el("li", { text: `${photos(st.gone)} went to Trash or Hidden meanwhile` })] : []), ...names);
    // drawn anew only when others are to press: the keyboard stays on one
    const now = st.over ? "over" : st.running ? "running" : "stopped";
    if (now !== acts) {
      acts = now;
      tools.replaceChildren(...(st.over ? [button("Clear", act("exportForget"))] : st.running ? [button("Stop", act("exportStop"))] : [button("Go on", act("exportAgain"), "primary"), button("Give up", act("exportForget"))]));
    }
    if (!st.over) again = setTimeout(refresh, st.running ? 500 : 3000);
  };
  const refresh = () => ask({ do: "exportState" }).then(show, fail);
  return { parts: [run, choose], start: refresh, leave: () => { left = true; clearTimeout(again); } };
}

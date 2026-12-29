// The frame round a viewer: the file read in a worker that is ended when it
// takes too long, the ways to look at it, and the text at once where the file
// can't be drawn. What is drawn in it is a viewer's own (solid.js, picture.js,
// table.js, fg.js), read when the first file of its kind opens.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import "../../kit/tabs.js";
import { MOST_BYTES } from "./read/bytes.js";

const LONGEST = 20_000; // ms a file may take to be read
// a kind's viewer and the worker that reads it
const solid = [() => import("./solid.js"), () => new Worker(new URL("./solid-worker.js", import.meta.url), { type: "module" })];
const picture = [() => import("./picture.js"), () => new Worker(new URL("./picture-worker.js", import.meta.url), { type: "module" })];
const table = [() => import("./table.js"), () => new Worker(new URL("./table-worker.js", import.meta.url), { type: "module" })];
const fg = [() => import("./fg.js"), () => new Worker(new URL("./fg-worker.js", import.meta.url), { type: "module" })];
const plan = [() => import("./plan.js"), () => new Worker(new URL("./plan-worker.js", import.meta.url), { type: "module" })];
const sheets = [() => import("./sheets.js"), () => new Worker(new URL("./sheets-worker.js", import.meta.url), { type: "module" })];
const paper = [() => import("./paper.js"), () => new Worker(new URL("./paper-worker.js", import.meta.url), { type: "module" })];
const VIEWERS = { docx: paper, odt: paper, xlsx: sheets, ods: sheets, stl: solid, "3mf": solid, step: solid, urdf: solid, obj: solid, image: picture, svg: picture, csv: table, tsv: table, fg, kicad_pcb: plan, kicad_mod: plan, gerber: plan, drill: plan, dxf: plan, dwg: plan, kicad_sch: plan, kicad_sym: plan };

adopt("preview", `
.pv { background: var(--paper); border: 1px solid var(--line); border-radius: var(--r-lg); overflow: hidden; }
.pv-head { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s2); min-height: 48px; padding: 0 var(--s2) 0 var(--s4); border-bottom: 1px solid var(--line); background: var(--bar); font-size: var(--t-sm); }
.pv-head .size { font-weight: 600; font-variant-numeric: tabular-nums; }
.pv-head .grow { flex: 1; }
.pv-ways { flex: none; width: auto; min-height: 48px; gap: var(--s4); align-self: stretch; border: 0; margin-right: var(--s2); }
.pv-ways button { font-size: var(--t-sm); margin: 0; }
.pv-tools { display: flex; align-items: center; gap: var(--s2); }
.pv-path { flex: none; padding: 14px var(--s4) 0; border: 0; background: var(--bar); color: inherit; font: 500 14px var(--mono); text-align: left; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; cursor: pointer; }
.pv-path:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv.change { display: flex; flex-direction: column; } .pv.change .pv-head { flex: none; }
.pv.change:not(:has(> .pv-plain, .pv-table)) { height: var(--pv-room); }
.pv.change .pv-body { flex: 1; min-height: 0; } .pv.change .pv-body > .pv-wait { height: 100%; }
.pv-body { position: relative; }
.pv.fill { flex: 1; min-height: 0; display: flex; flex-direction: column; border: 0; border-radius: 0; } .pv.fill .pv-head { flex: none; }
.pv.fill .pv-body { flex: 1; min-height: 0; overflow: hidden; } .pv.fill .pv-body:has(> .pv-fg) { overflow: auto; } .pv.fill .pv-body > .pv-wait { height: 100%; }
c-preview.fill > .pv-plain, .pv.fill > .pv-plain { flex: 1; min-height: 0; margin: 0; overflow: auto; } c-preview.fill .pv-plain > .fv-page { width: auto; }
c-preview.fill > .pv:not(.fill) { flex: none; border-width: 0 0 1px; border-radius: 0; }
c-preview.fill > .pv:only-child:not(.fill) { flex: 1; display: grid; place-items: center; border: 0; font-size: var(--t); }
.pv-names { position: absolute; inset: 0; display: flex; pointer-events: none; }
.pv-names span { flex: 1; padding: var(--s3) var(--s4); font: 600 var(--t-sm) var(--sans); color: var(--ink-3); }
.pv-names span + span { border-left: 1px solid var(--line); }
.pv-said { display: flex; align-items: center; justify-content: space-between; gap: var(--s4); min-height: 48px; padding: var(--s2) var(--s4); color: var(--ink-3); font-size: var(--t-sm); }
.pv-keys { display: flex; gap: var(--s3); white-space: nowrap; }
.pv-key { display: inline-flex; align-items: center; gap: 6px; color: var(--ink-3); }
.pv-key::before { content: ""; width: 10px; height: 10px; border-radius: 3px; background: var(--green); }
.pv-key.gone::before { background: var(--danger); }
.pv-plain:empty { display: none; }
.pv-plain { margin-top: var(--s4); }
.pv .pv-plain { margin: 0; } .pv .pv-plain > * { border: 0; border-radius: 0; }
.pv .pv .pv-head { display: none; } .pv .pv { border: 0; border-radius: 0; }
@media (max-width: 640px) {
  .pv-head { gap: 0 var(--s2); padding: 0 var(--s2) 0 var(--s3); }
  .pv-ways:not([hidden]) { width: 100%; min-height: 44px; border-bottom: 1px solid var(--line-soft); }
  .pv-path { padding-left: var(--s3); }
  .pv-tools { gap: 0; min-height: 44px; flex-wrap: wrap; }
  .pv-keys { flex-wrap: wrap; white-space: normal; }
  .pv-names { flex-direction: column; }
  .pv-names span + span { border-left: 0; border-top: 1px solid var(--line); }
}
`);

// A viewer is `make(frame)`: { heard(data), show(way), leave() }. `heard` takes
// what its worker says and answers true once there is something to see, "done"
// once that is all, or a promise of these; `asks` keeps its worker; `show` one of the ways it offered. Of the frame it uses
// `of` (preview.js), `body`, `size`, `tools`, `offer`, `plainly`, `ask`
export function open(root, of) {
  const began = performance.now();
  let over = false, left = false, worker = null, late = 0, viewer = null, way = null, seen = false;
  const size = el("span", { className: "size" });
  const ways = el("c-tabs", { className: "pv-ways", ariaLabel: "Show as", hidden: true, onchange: (e) => show(e.detail) });
  const tools = el("div", { className: "pv-tools" });
  const body = el("div", { className: "pv-body" }, el("div", { className: "pv-wait", text: "Loading…" }));
  const text = el("div", { className: "pv-plain" });
  const head = el("div", { className: "pv-head" }, ways, size, el("span", { className: "grow" }), tools);
  const name = () => el("button", { type: "button", className: "pv-path", text: of.path, title: of.path, onclick: () => root.bring() }); // a heading to press: the kit's button looks like one
  const box = el("div", { className: `pv${of.change ? " change" : of.fill ? " fill" : ""}` }, of.change ? name() : null, head, body);
  const stop = () => { clearTimeout(late); worker?.terminate(); worker = null; };
  const wait = (then) => { clearTimeout(late); late = setTimeout(then, LONGEST); };

  // no picture: why, in a line, and the file as it was shown before there were viewers
  function plainly(why) {
    if (over) return;
    stop();
    over = true;
    viewer?.leave();
    root.dataset.state = "plain";
    if (of.none) { root.replaceChildren(of.none(why)); return; }
    const said = el("div", { className: "pv-said", role: "status" }, el("span", { text: why }), of.text || !of.file || of.fill ? null : el("c-button", { label: "Download", size: "small", onclick: save }));
    root.replaceChildren(...[el("div", { className: "pv" }, said), of.text ? el("div", { className: "pv-plain" }, of.plain?.() ?? null) : null].filter(Boolean));
  }

  // no text to fall back to: the file itself
  let held = null;
  const drop = () => { if (held) URL.revokeObjectURL(held); held = null; };
  async function save({ currentTarget: button }) {
    button.disabled = true;
    try {
      const got = await of.file();
      if (left) return;
      drop();
      held = URL.createObjectURL(new Blob([got].flat().map((b) => (typeof b === "string" ? Uint8Array.from(atob(b), (c) => c.charCodeAt(0)) : b)), { type: "application/octet-stream" }));
      const a = el("a", { href: held, download: of.name.split("/").pop() });
      document.body.append(a);
      a.click();
      a.remove();
      setTimeout(drop, 10_000);
    } catch (e) { console.error("preview:", e); button.before(el("span", { text: `This file can't be fetched: ${e.message ?? e}` })); }
    button.disabled = false;
  }

  function show(next) {
    way = next;
    ways.active = way;
    const drawn = way !== "text";
    if (!drawn && !text.firstChild) text.append(of.plain());
    body.hidden = tools.hidden = size.hidden = !drawn;
    if (drawn) { text.remove(); if (way) viewer?.show(way); } else box.append(text);
  }
  const words = typeof of.text === "string" ? of.text : "Text";
  // the ways there are now, [[key, label]]; the first is shown, or stays
  function offer(list) {
    const all = [...list, ...(of.text ? [["text", words]] : [])];
    ways.tabs = all.map(([key, label]) => ({ key, label }));
    ways.hidden = all.length < 2;
    show(all.some(([key]) => key === way) ? way : all[0][0]);
  }

  const frame = { of, root, body, size, tools, offer, plainly,
    ask: (what) => worker?.postMessage({ ask: true, ...what }) };

  async function heard({ data }) {
    if (over) return;
    try {
      if (data.is === "wants") { await fetched(data); return; }
      if (data.is === "bad") { plainly(data.why); return; }
      const all = await viewer.heard(data);
      if (!all || over) return;
      seen = true;
      root.dataset.state ??= "shown";
      root.took ??= performance.now() - began;
      if (all === "done") { root.dataset.state = "done"; clearTimeout(late); if (!viewer.asks) stop(); }
    } catch (e) {
      console.error("preview:", e);
      plainly("This file can't be drawn.");
    }
  }

  // a file its reader wants beside this one, from the first place it is in
  async function fetched({ of: side, paths }) {
    let got = null;
    for (const path of paths) { if (over || got) break; got = await of.beside?.(path, side).catch(() => null) ?? null; } // not there: the next
    if (!over) frame.ask({ got });
  }

  delete root.took;
  root.replaceChildren(box);
  // the app may take seconds to draw it: its text is there meanwhile
  if (of.made && of.text) {
    ways.tabs = [{ key: "", label: of.kind === "dwg" ? "Drawing" : "3D" }, { key: "text", label: words }];
    ways.active = "";
    ways.hidden = false;
  }
  (async () => {
    if (of.size > MOST_BYTES) { plainly("This file is too large to be shown here."); return; }
    if (!Object.hasOwn(VIEWERS, of.kind)) { plainly("This kind of picture can't be shown here."); return; }
    const [viewers, reads] = VIEWERS[of.kind];
    // made while the file is read: the first picture in a browser takes it a moment
    const coming = viewers().then(({ make }) => { if (!over) viewer = make(frame); });
    coming.catch(() => { /* said below */ });
    let old, now;
    try { [old, now] = await Promise.all([of.old?.(), of.now?.()]); } catch (e) { if (!of.made) console.error("preview:", e); plainly(of.made ? `${e.message ?? e}` : `This file can't be fetched: ${e.message ?? e}`); return; }
    if (over) return;
    try {
      worker = reads();
      // only the present reader is heard: one that was ended may have spoken before
      const reader = worker, mine = (then) => (m) => { if (reader === worker) then(m); };
      reader.onmessage = mine((m) => (viewer ? heard(m) : coming.then(() => mine(heard)(m), () => { /* said below */ })));
      reader.onerror = mine((e) => { console.error("preview:", e.message); if (!seen) plainly("This file can't be read."); });
    } catch (e) { console.error("preview:", e); plainly("This device can't show this file."); return; }
    wait(() => (seen ? stop() : plainly("This file takes too long to draw.")));
    const all = old !== undefined && now !== undefined ? { old, now } : { now: now ?? old };
    // a file in pieces goes over in pieces: the page is never held for long
    for (const [to, bytes] of Object.entries(all)) {
      if (!Array.isArray(bytes)) continue;
      all[to] = [];
      for (const piece of bytes) { worker?.postMessage({ of: to, piece }); await new Promise((done) => setTimeout(done, 0)); }
    }
    worker?.postMessage({ kind: of.kind, name: of.name, from: of.from, edit: Boolean(of.edit), ...all }, [...new Set(Object.values(all).filter((b) => b instanceof ArrayBuffer))]);
    try { await coming; } catch (e) { console.error("preview:", e); plainly(e.said ?? "This device can't show this file."); }
  })();

  return () => { over = left = true; drop(); stop(); viewer?.leave(); viewer = null; };
}

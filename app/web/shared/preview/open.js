// The frame round a viewer: the file read in a worker that is ended when it
// takes too long, a switch to the text, and the text at once where the file
// can't be drawn.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { menuButton } from "../../kit/menu.js";
import "../../kit/button.js";
import "../../kit/iconbutton.js";
import "../../kit/tabs.js";
import { view3d, NoPicture, FACES } from "./view3d.js";
import { MOST_BYTES } from "./read/bytes.js";

const LONGEST = 20_000; // ms a file may take to be read
adopt("preview", `
.pv { background: var(--paper); border: 1px solid var(--line); border-radius: var(--r-lg); overflow: hidden; }
.pv-head { display: flex; align-items: center; gap: var(--s2); min-height: 48px; padding: 0 var(--s2) 0 var(--s4); border-bottom: 1px solid var(--line); background: var(--bar); font-size: var(--t-sm); }
.pv-head .size { font-weight: 600; font-variant-numeric: tabular-nums; }
.pv-head .grow { flex: 1; }
.pv-ways { width: auto; gap: var(--s4); align-self: stretch; border: 0; margin-right: var(--s2); }
.pv-ways button { font-size: var(--t-sm); margin: 0; }
.pv-tools { display: flex; align-items: center; gap: var(--s2); }
.pv-path { padding: 14px var(--s4) 0; background: var(--bar); font: 500 14px var(--mono); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.pv-body { position: relative; }
.pv-3d { position: relative; height: clamp(300px, calc(100vh - 330px), 900px); background: linear-gradient(var(--paper), var(--ground)); }
.pv.change .pv-3d { height: clamp(300px, 56vh, 640px); }
.pv-canvas { display: block; width: 100%; height: 100%; touch-action: none; cursor: grab; outline-offset: -2px; }
.pv-canvas.held { cursor: grabbing; }
.pv-cube { position: absolute; top: var(--s1); right: var(--s1); width: 92px; height: 92px; }
.pv-names { position: absolute; inset: 0; display: flex; pointer-events: none; }
.pv-names span { flex: 1; padding: var(--s3) var(--s4); font: 600 var(--t-sm) var(--sans); color: var(--ink-3); }
.pv-names span + span { border-left: 1px solid var(--line); }
.pv-said { display: flex; align-items: center; min-height: 48px; padding: var(--s2) var(--s4); color: var(--ink-3); font-size: var(--t-sm); }
.pv-keys { display: flex; gap: var(--s3); white-space: nowrap; }
.pv-key { display: inline-flex; align-items: center; gap: 6px; color: var(--ink-3); }
.pv-key::before { content: ""; width: 10px; height: 10px; border-radius: 3px; background: var(--green); }
.pv-key.gone::before { background: var(--danger); }
.pv-plain:empty { display: none; }
.pv-plain { margin-top: var(--s4); }
.pv .pv-plain { margin: 0; } .pv .pv-plain > * { border: 0; border-radius: 0; }
@media (max-width: 640px) {
  .pv-head { flex-wrap: wrap; gap: 0 var(--s2); padding: 0 var(--s2) 0 var(--s3); }
  .pv-ways:not([hidden]) { width: 100%; min-height: 44px; border-bottom: 1px solid var(--line-soft); }
  .pv-path { padding-left: var(--s3); }
  .pv-tools { gap: 0; min-height: 44px; }
  .pv-names { flex-direction: column; }
  .pv-names span + span { border-left: 0; border-top: 1px solid var(--line); }
  .pv-3d { height: min(62vh, 460px); }
}
`);

const length = (v) => (v >= 1000 ? v.toFixed(0) : v >= 100 ? v.toFixed(1) : v >= 0.1 || v === 0 ? v.toFixed(2) : v.toPrecision(2)).replace(/(\.\d*?)0+$/, "$1").replace(/\.$/, "");
export const sizes = ({ min, max }) => `${min.map((v, k) => length(Math.round((max[k] - v) * 1e5) / 1e5)).join(" × ")} mm`;

export function open(root, of) {
  const began = performance.now();
  let over = false, worker = null, late = 0, eye = null, way = null, models = {};
  const size = el("span", { className: "size" });
  const ways = el("c-tabs", { className: "pv-ways", ariaLabel: "Show as", onchange: (e) => show(e.detail) });
  const tools = el("div", { className: "pv-tools" });
  const body = el("div", { className: "pv-body" }, el("div", { className: "pv-wait", text: "Loading…" }));
  const text = el("div", { className: "pv-plain" });
  const head = el("div", { className: "pv-head" }, ways, size, el("span", { className: "grow" }), tools);
  const named = () => (of.change ? el("div", { className: "pv-path", text: of.path, title: of.path }) : null);
  const box = el("div", { className: `pv${of.change ? " change" : ""}` }, named(), head, body);

  // no picture: why, in a line, and the file as it was shown before there were viewers
  function plainly(why) {
    if (over) return;
    stop();
    made?.leave();
    made = eye = null;
    const plain = of.plain?.();
    root.dataset.state = "plain";
    root.replaceChildren(el("div", { className: "pv" }, el("div", { className: "pv-said", role: "status", text: why })), el("div", { className: "pv-plain" }, plain ?? null));
  }
  const stop = () => { clearTimeout(late); worker?.terminate(); worker = null; };

  function show(next) {
    way = next;
    ways.active = way;
    const drawn = way !== "text";
    if (!drawn && !text.firstChild) text.append(of.plain());
    body.hidden = !drawn;
    tools.hidden = !drawn;
    size.hidden = !drawn;
    if (drawn) text.remove(); else box.append(text);
    if (!drawn || !eye) return;
    if (way === "beside") eye.show([{ model: models.old, name: "Before" }, { model: models.now, name: "After" }], `${of.name} before and after`);
    else if (way === "over") eye.show([{ model: models.over }], `What changed in ${of.name}`);
    else eye.show([{ model: models.now }], `${of.name} in 3D`);
    keys.hidden = way !== "over";
    if (way === "over" && !models.over.changed) keys.textContent = "The same shape";
  }
  const keys = el("span", { className: "pv-keys", hidden: true }, el("span", { className: "pv-key", text: "Added" }), el("span", { className: "pv-key gone", text: "Removed" }));
  function offer(list) {
    ways.tabs = list.map(([key, label]) => ({ key, label }));
    ways.hidden = list.length < 2;
  }

  // the first of these in a browser takes it a moment: made while the file is read
  let made = null;
  const canvas = () => (made ??= view3d({ gone: plainly }));
  function drawn(model) {
    if (!eye) {
      eye = canvas();
      body.replaceChildren(eye.root);
      const edges = el("c-iconbutton", { icon: "cube", label: "Edges", size: "small", pressed: true, onclick: () => { eye.edges = !eye.edges; edges.pressed = eye.edges; } });
      const views = menuButton(el("c-button", { label: "View", variant: "quiet", size: "small" }), () => [...FACES.map(([label, from]) => ({ label, onpick: () => eye?.from(from) })), "-", { label: "Corner", onpick: () => eye?.from([1, -1, 1]) }], { label: "View" });
      tools.replaceChildren(keys, views, edges, el("c-iconbutton", { icon: "full", label: "Fit", size: "small", onclick: () => eye?.fit() }));
      root.view = eye;
    }
    size.textContent = sizes(model);
  }

  const heard = ({ data }) => {
    if (over) return;
    try {
      if (data.is === "bad") { plainly(data.why); return; }
      if (data.is === "first" || data.is === "done") {
        models.now = data.model;
        drawn(data.model);
        const alone = of.change ? [["now", of.old ? "Before" : "After"]] : [["now", "3D"]];
        if (!ways.tabs) offer([...alone, ...(of.text ? [["text", "Text"]] : [])]);
        if (way !== "text") show("now");
      } else if (data.is === "pair") {
        models = { old: data.old, now: data.now };
        drawn(data.now);
        const a = sizes(data.old), b = sizes(data.now);
        size.textContent = a === b ? b : `${a} → ${b}`;
        offer([["beside", "Side by side"], ...(of.text ? [["text", "Text"]] : [])]);
        show("beside");
      } else if (data.over) {
        models.over = data.over;
        offer([["beside", "Side by side"], ["over", "Overlay"], ...(of.text ? [["text", "Text"]] : [])]);
        if (way) show(way);
      }
      root.dataset.state ??= "shown";
      root.took ??= performance.now() - began;
      if (data.is === "done" || data.is === "over") { root.dataset.state = "done"; stop(); }
    } catch (e) {
      console.error("preview:", e);
      plainly(e instanceof NoPicture ? "This device can't draw 3D here." : "This file can't be drawn.");
    }
  };

  delete root.took;
  root.replaceChildren(box);
  ways.hidden = true;
  (async () => {
    if (of.size > MOST_BYTES) { plainly("This file is too large to be shown here."); return; }
    let old, now;
    try { [old, now] = await Promise.all([of.old?.(), of.now?.()]); } catch (e) { console.error("preview:", e); plainly(`This file can't be fetched: ${e.message ?? e}`); return; }
    if (over) return;
    try { worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" }); } catch (e) { console.error("preview:", e); plainly("This device can't show this file."); return; }
    late = setTimeout(() => (eye ? stop() : plainly("This file takes too long to draw.")), LONGEST);
    try { canvas(); } catch (e) { console.error("preview:", e); plainly("This device can't draw 3D here."); return; }
    // only the present reader is heard: one that was ended may have spoken before
    const reader = worker;
    reader.onmessage = (e) => { if (reader === worker) heard(e); };
    reader.onerror = (e) => { if (reader !== worker) return; console.error("preview:", e.message); if (!eye) plainly("This file can't be read."); };
    const all = old !== undefined && now !== undefined ? { old, now } : { now: now ?? old };
    // a file in pieces goes over in pieces: the page is never held for long
    for (const [to, bytes] of Object.entries(all)) {
      if (!Array.isArray(bytes)) continue;
      all[to] = [];
      for (const piece of bytes) { worker?.postMessage({ of: to, piece }); await new Promise((done) => setTimeout(done, 0)); }
    }
    worker?.postMessage({ kind: of.kind, ...all }, [...new Set(Object.values(all).filter((b) => b instanceof ArrayBuffer))]);
  })();

  return () => { over = true; stop(); made?.leave(); made = eye = null; models = {}; };
}

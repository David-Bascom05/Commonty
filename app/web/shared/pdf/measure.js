// Measuring on a PDF's pages: the person clicks along what is to be measured,
// and is told how long that is, or how large what it goes around. Nothing of it
// is kept, and the PDF is not changed.
//
//   pdfMeasure(root, pages, { onDone })
//     ->  { load(box, page, size), unload(page), open(), leave(then), close() }
//
// - load, unload: as in marks.js; size: { w, h } in points, with `unit` where the PDF makes its points larger
// - onDone(): the person goes back to reading
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { along, around, number } from "./parts.js";
import "../../kit/select.js";

const UNITS = { mm: 0.001, cm: 0.01, m: 1, km: 1000, in: 0.0254, ft: 0.3048 };   // in metres
const NAMES = { mm: "millimetres", cm: "centimetres", m: "metres", km: "kilometres", in: "inches", ft: "feet" };
const POINT = 0.0254 / 72;   // on paper, in metres
const MOST = 500;            // corners of one line
const HOW = "Click where it begins and at each corner. Drag a point to move it.";

const said = (n) => n.toLocaleString("en", { maximumSignificantDigits: 4 });

export function pdfMeasure(root, pages, { onDone }) {
  const near = new Map();    // page near the screen -> { layer, size }
  let points = [], page = -1, unit = 1;   // the line, the page it is on, and what the PDF makes of that page's points
  let held = -1;             // the point the keys move
  let times = 1;             // how many times larger it is than on paper
  let measuring = false;
  let asking = null;

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const what = el("c-select", { label: "Measure", bare: true, size: "small", value: "length", options: [{ value: "length", label: "Length" }, { value: "area", label: "Area" }], onchange: show });
  const units = el("c-select", { label: "Unit", bare: true, size: "small", value: "mm", options: Object.keys(UNITS).map((value) => ({ value, label: value })), onchange: show });
  const tells = el("span", { className: "pdfv-said", role: "status" });
  const undo = () => { points = points.slice(0, -1); held = points.length - 1; show(); };
  const backs = button("Undo", undo);
  const clears = button("Start again", () => { points = []; held = -1; show(); });
  const bars = el("div", { className: "pdfv-marking" }, el("div", { className: "pdfv-bar" }, el("b", { className: "pdfv-name", text: "Measure" }), tells, what, units,
    el("span", { className: "pdfv-acts" }, button("Scale", scale), backs, clears, button("Done", () => leave()))));

  const real = () => POINT * unit * times / UNITS[units.value];   // a point of the page in the unit chosen
  function result() {
    const u = units.value, scaled = times === 1 ? "" : `, at 1 : ${said(times)}`;
    if (points.length < 2) return HOW;
    if (what.value === "length") return `${said(along(points) * real())} ${u}${scaled}`;
    if (points.length < 3) return "An area needs three points or more.";
    const area = around(points);
    return area === null ? "The line crosses itself, so it has no one area." : `${said(area * real() ** 2)} ${u}², ${said(along(points, true) * real())} ${u} around${scaled}`;
  }

  function draw(at) {
    const p = near.get(at);
    if (!p) return;
    const { layer, size: { w, h } } = p, had = document.activeElement?.closest?.(".pdfv-point") && layer.contains(document.activeElement);
    if (at !== page || !points.length) { layer.replaceChildren(); return; }
    // the page writes no attributes by hand (app/core's audit.rs): by each element's own properties
    const over = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    Object.assign(over.viewBox.baseVal, { width: w, height: h });
    over.ariaHidden = "true";
    const line = document.createElementNS("http://www.w3.org/2000/svg", what.value === "area" ? "polygon" : "polyline");
    for (const [x, y] of points) line.points.appendItem(Object.assign(over.createSVGPoint(), { x, y }));
    over.append(line);
    layer.replaceChildren(over, ...points.map(([x, y], i) => el("i", { className: "pdfv-point", role: "button", tabIndex: 0, dataset: { at: String(i) }, ariaLabel: `Point ${i + 1}. Arrow keys move it.`, style: `left:${x / w * 100}%;top:${y / h * 100}%` })));
    if (had) layer.querySelectorAll(".pdfv-point")[held]?.focus({ preventScroll: true });
  }
  function show() {
    near.forEach((_, at) => draw(at));
    tells.textContent = result();
    backs.disabled = clears.disabled = !points.length;
  }

  // how much larger it is than on the page: as the drawing says ("1 : 100"), or by a line whose length is known
  function scale() {
    const line = points.length > 1 ? along(points) * POINT * unit : 0;
    const by = el("c-select", { label: "The page is", value: times === 1 ? "paper" : "ratio", options: [{ value: "paper", label: "As large as it is on paper" }, { value: "ratio", label: "Drawn at a scale" }, ...(line ? [{ value: "known", label: "Known by the line I drew" }] : [])] });
    const ratio = el("c-field", { label: "Scale, 1 to", value: times === 1 ? "" : String(Math.round(times * 100) / 100), placeholder: "100", inputmode: "decimal", maxlength: 12 });
    const known = el("c-field", { label: `The line is this long, in ${NAMES[units.value]}`, inputmode: "decimal", maxlength: 12 });
    const which = () => { ratio.hidden = by.value !== "ratio"; known.hidden = by.value !== "known"; };
    by.addEventListener("change", which);
    which();
    const done = () => {
      const field = by.value === "ratio" ? ratio : by.value === "known" ? known : null, n = field ? number(field.value) : 1;
      if (n === null) { field.error = "Write a number above 0, without a mark for thousands."; field.focus(); return; }
      times = by.value === "known" ? n * UNITS[units.value] / line : n;
      asking.close();
    };
    for (const f of [ratio, known]) f.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); done(); } });
    asking = popup({ title: "Scale", className: "small", onclose: () => { asking = null; show(); }, body: el("div", { className: "pdfv-ask" }, by, ratio, known), foot: [button("Cancel", () => asking.close()), button("Set", done, "primary")] });
  }

  function hand(at, { layer, size }) {
    const { w, h } = size;
    const spot = (e) => {
      const r = layer.getBoundingClientRect();
      return [Math.max(0, Math.min(w, (e.clientX - r.left) / r.width * w)), Math.max(0, Math.min(h, (e.clientY - r.top) / r.height * h))];
    };
    const add = (to) => {
      // a line stays on its page: on another one a new one begins
      if (at !== page) [page, unit, points] = [at, size.unit ?? 1, []];
      if (points.length >= MOST) return;
      points = [...points, to];
      held = points.length - 1;
      show();
    };
    const move = (i, to) => { points = points.map((p, n) => n === i ? to : p); held = i; show(); };
    let drags = -1, dragged = false;
    layer.addEventListener("pointerdown", (e) => {
      dragged = false;
      const point = e.target.closest(".pdfv-point");
      if (!point || !e.isPrimary || e.button !== 0) return;
      drags = held = Number(point.dataset.at);
      layer.setPointerCapture(e.pointerId);
    });
    layer.addEventListener("pointermove", (e) => { if (drags >= 0 && e.isPrimary) { dragged = true; move(drags, spot(e)); } });
    for (const end of ["pointerup", "pointercancel"]) layer.addEventListener(end, () => { drags = -1; });
    // a click and no press, so that a finger can still scroll
    layer.addEventListener("click", (e) => {
      if (dragged || e.target.closest(".pdfv-point")) { dragged = false; return; }
      let to = spot(e);
      const from = at === page ? points.at(-1) : null;
      // straight across or down
      if (e.shiftKey && from) to = Math.abs(to[0] - from[0]) > Math.abs(to[1] - from[1]) ? [to[0], from[1]] : [from[0], to[1]];
      add(to);
    });
    layer.addEventListener("keydown", (e) => {
      const by = { ArrowRight: [1, 0], ArrowLeft: [-1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key], point = e.target.closest(".pdfv-point");
      if (by && point) {
        const i = Number(point.dataset.at), step = e.shiftKey ? 10 : 1, [x, y] = points[i];
        move(i, [Math.max(0, Math.min(w, x + by[0] * step)), Math.max(0, Math.min(h, y + by[1] * step))]);
      } else if (e.key === "Enter" && !point) {
        const [x, y] = at === page && points.length ? points.at(-1) : [w / 2, h / 2 - 20];
        add([x, Math.min(h, y + 20)]);
        layer.querySelector(".pdfv-point:last-child").focus({ preventScroll: true });
      } else return;
      e.preventDefault();
      e.stopPropagation();
    });
  }

  const keys = (e) => {
    if (!measuring || document.querySelector(".c-popup") || !points.length || e.target.closest?.("input, select")) return;
    if (e.key === "Backspace" || ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z")) { e.preventDefault(); undo(); }
  };
  root.addEventListener("keydown", keys);

  function load(box, at, size) {
    if (!measuring || near.has(at)) return;
    const layer = el("div", { className: "pdfv-measure", role: "group", tabIndex: 0, ariaLabel: `Page ${at + 1}. Enter puts a point on it.` });
    near.set(at, { layer, size });
    box.append(layer);
    hand(at, { layer, size });
    draw(at);
  }
  function unload(at) {
    near.get(at)?.layer.remove();
    near.delete(at);
  }

  function open() {
    measuring = true;
    pages.parentElement.before(bars);
    show();
  }
  // nothing is lost: there is nothing to ask
  function leave(then) {
    measuring = false;
    [points, page, held] = [[], -1, -1];
    [...near.keys()].forEach(unload);
    bars.remove();
    onDone();
    then?.();
  }
  return { load, unload, open, leave, close() { asking?.close(); root.removeEventListener("keydown", keys); bars.remove(); } };
}

// The marks on a PDF's pages: drawn over the pictures always, and put on and
// taken off while the person marks, each step undone. Nothing is written
// before Save, and Save leaves the person here.
//
//   pdfMarks(root, pages, { ask, picture, redraw, onSaved, onDone, onAnswer })
//     ->  { load(box, page, size), unload(page), lay(), open(tool, mark), use(tool), tell(comment), holds(), leave(then), bare(page), close() }
//
// - ask(action): the viewer's way to the `pdf` command
// - picture(mark): the address of the picture a mark is
// - redraw(page): the page's own picture is another now, for `bare` says so; done when it is there
// - bare(page): the places of the marks its picture is to leave out. Marks this window would not draw alike (kept) are in
//   the page's picture as the file has them, and only one taken off, moved or made larger is left out of it
// - load, unload: a page comes near and goes; lay: the pages are others now
// - onSaved(session): the PDF saved is another session, its pages the same
// - onDone: the person goes back to reading
// - onAnswer(mark): the person who reads a comment wants to answer it: `open` with a tool and the mark. None: they cannot
// - tell(comment): the comment that is looked for, with its page and place, shown as such; none: no more
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import { choosePicture } from "./add.js";
import { boxed, nearest } from "./words.js";

// what goes into the PDF, not the app's own colours
const COLORS = [{ key: "#ffe66d", label: "Yellow" }, { key: "#a8e6b0", label: "Green" }, { key: "#ffb3a7", label: "Red" }, { key: "#a9d2ff", label: "Blue" }];
const INKS = [{ key: "#1a1a1a", label: "Black" }, { key: "#1d4ed8", label: "Blue" }, { key: "#c81e1e", label: "Red" }, { key: "#15803d", label: "Green" }];
const WIDTHS = [{ value: "1", label: "Thin" }, { value: "2", label: "Medium" }, { value: "4", label: "Thick" }];   // of a line drawn, in points
const FIGURES = [{ value: "arrow", label: "Arrow" }, { value: "line", label: "Line" }, { value: "rect", label: "Rectangle" }, { value: "ellipse", label: "Ellipse" }];
const LEAN = [0.88, 0.475];   // the sides of an arrow's head, as `marks.rs` has them
const SIZES = [{ key: 9, label: "Small" }, { key: 12, label: "Normal" }, { key: 18, label: "Large" }];
const PAD = 2, PITCH = 1.2, RISE = 0.93;    // the text in its box, as `lines.rs` has it
const MOVED = 4;           // the window's pixels a pointer goes before it draws

const SIGN = 20;           // a note's sign on the page, in points

const click = matchMedia("(pointer: coarse)").matches ? "Tap" : "Click";
// what the person can put on a page: its place in the viewer's bar is the viewer's
export const TOOLS = [{ key: "highlight", label: "Highlight", icon: "highlight" }, { key: "underline", label: "Underline", icon: "underline" }, { key: "strike", label: "Strike out", icon: "strike" }, { key: "note", label: "Note", icon: "comment" },
  { key: "draw", label: "Draw", icon: "pen" }, { key: "shape", label: "Shapes", icon: "rect" }, { key: "stamp", label: "Stamp", icon: "stamp" }, { key: "picture", label: "Picture", icon: "photos" }, { key: "text", label: "Text", icon: "text" }, { key: "sign", label: "Signature", icon: "sign" }];
const NAMES = { highlight: "Highlight", underline: "Underline", strike: "Struck out", note: "Note", draw: "Drawing", text: "Text", stamp: "Stamp", picture: "Picture" };
const STAMPS = ["Approved", "Paid", "Draft", "Confidential", "Void"];
const PRESSES = [{ key: 14, label: "Small" }, { key: 24, label: "Normal" }, { key: 40, label: "Large" }];
const today = () => new Date().toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });
const PENS = [{ key: 90, label: "Small" }, { key: 140, label: "Normal" }, { key: 200, label: "Large" }];   // how wide a signature is
const HOW = {
  highlight: `Drag over words. ${click} a highlight to change it.`,
  underline: `Drag over words. ${click} a line to change it.`,
  strike: `Drag over words. ${click} a line to change it.`,
  draw: matchMedia("(pointer: coarse)").matches ? "Draw with a finger. Scroll with two." : "Draw on the page. Click a line to change it.",
  shape: "Drag from one end to the other. Shift keeps it straight or even. " + `${click} one to change it.`,
  note: `${click} where the note goes, or a note to change it. Drag to move it.`,
  text: `${click} where the text goes, or a text to change it. Drag to move it.`,
  stamp: `${click} where the stamp goes, or a stamp to change it. Drag to move it.`,
  picture: `${click} where the picture goes. Drag one to move it, or its corners to change its size.`,
  sign: `${click} where your signature goes. Drag it to move it.`,
};
// a line under or through words, in a box of them of height 1: where its middle is, as `marks.rs` has it
const LINES = { underline: 0.95, strike: 0.6 }, THICK = 0.06;
const LEAST = 10;          // how narrow or low a picture is made, in points
// what lies between two corners, and is picked to be moved and to be made larger
const cornered = (kind) => kind === "shape" || kind === "picture";
// what is laid over words, a box to a line of them
const spans = (kind) => kind === "highlight" || kind in LINES;
const NONE = { gone: [], fresh: [], said: [] };

export function pdfMarks(root, pages, { ask, picture, redraw, onSaved, onDone, onAnswer = null }) {
  const near = new Map();    // page near the screen -> { layer, size, saved, words }
  // what is to change: marks and answers of the file taken off, marks put on, answers said ({ page, to, text }). A value; undo is the one before
  let now = NONE;
  let before = [];
  let picked = null;
  let told = null;           // the comment looked for in the list: { page, at, fresh }
  let figure = FIGURES[0].value;
  const wide = { draw: 2, shape: 2 };
  const chosen = { shape: INKS[2].key, highlight: COLORS[0].key, underline: INKS[2].key, strike: INKS[2].key, note: COLORS[0].key, draw: INKS[0].key, text: INKS[0].key, stamp: INKS[2].key };
  let stamped = { words: STAMPS[0].toUpperCase(), dated: true, size: PRESSES[1].key };   // as last put, for the next place
  let signature = { lines: [], wide: PENS[1].key };   // as last drawn, for the next place
  let letters = SIZES[1].key;
  let tool = TOOLS[0].key;
  let marking = false;
  let saving = false;
  let closed = false;

  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const undoes = button("Undo", undo);
  const leaves = button("Done", () => leave());
  const saves = button("Save", save, "primary");
  const deletes = button("Delete", remove);
  const writes = button("Comment", () => { if (!saving && picked) write(picked); });
  const kindOf = (t) => t === "sign" ? "draw" : t;
  const colors = el("c-tabs", { tabs: COLORS, active: chosen[kindOf(tool)], ariaLabel: "Colour" });
  const figures = el("c-select", { label: "Shape", bare: true, size: "small", options: FIGURES, value: figure, hidden: true });
  const widths = el("c-select", { label: "Line", bare: true, size: "small", options: WIDTHS, value: "2", hidden: true });
  // while a mark is picked
  const picks = el("span", { className: "pdfv-acts", hidden: true }, writes, deletes);
  const name = el("b", { className: "pdfv-name" });
  const said = el("span", { className: "pdfv-said", role: "status" });
  const wrong = el("div", { className: "pdfv-wrong" });
  const bars = el("div", { className: "pdfv-marking" },
    el("div", { className: "pdfv-bar" }, name, said, picks, figures, widths, colors, el("span", { className: "pdfv-acts" }, undoes, leaves, saves)),
    wrong);

  const called = (m) => m.kind === "shape" ? FIGURES.find((f) => f.value === m.figure).label : m.kind === "kept" ? m.name : NAMES[m.kind];
  // the tools that draw wherever the pointer goes
  const strokes = () => tool === "draw" || tool === "shape";
  const holds = () => now.gone.length + now.fresh.length + now.said.length > 0;
  // the marks a page's picture leaves out, as they were asked for last. `flat`: all are in it again, being saved
  const bared = new Map();
  let flat = false;
  const bare = (page) => flat ? [] : now.gone.filter((g) => g.page === page && g.kind === "kept").map((g) => g.at).sort((a, b) => a - b);
  const undress = (page) => {
    const key = bare(page).join("-");
    if ((bared.get(page) ?? "") === key) return null;
    bared.set(page, key);
    return redraw(page);
  };
  const off = (page, at) => now.gone.some((g) => g.page === page && g.at === at);
  // a picture as it is shown: the same element however often its page is drawn, so that it does not blink
  function shownAs(m, imgs) {
    const src = picture(m);
    if (!imgs.has(src)) imgs.set(src, el("img", { className: "pdfv-photo", alt: "", draggable: false, src }));
    return imgs.get(src);
  }
  // a mark's place in the file, though it was changed since; none: it is not there yet
  const placeOf = (m) => m.at ?? m.was?.at;
  // what is answered to it: what the file has, and what was said now
  const talk = (m) => [...(m.answers ?? []).filter((a) => !off(m.page, a.at)), ...now.said.filter((a) => a.page === m.page && a.to === placeOf(m))];
  const on = (page) => [...(near.get(page)?.saved ?? []).filter((m) => !off(page, m.at)), ...now.fresh.filter((m) => m.page === page)];

  const place = ([l, t, r, b], { w, h }) => `left:${l / w * 100}%;top:${t / h * 100}%;width:${(r - l) / w * 100}%;height:${(b - t) / h * 100}%`;

  // the points a line does not have yet put on its end
  function longer(over, { points }, all) {
    for (const [x, y] of all.slice(points.numberOfItems)) points.appendItem(Object.assign(over.createSVGPoint(), { x, y }));
  }

  // the lines a drawing or a shape is made of, near enough to know what is on it
  function traced(m) {
    if (m.kind === "draw") return m.lines;
    if (m.kind === "picture") return [[m.from, m.to]];
    if (m.kind === "kept") return m.lines;
    const [[ax, ay], [bx, by]] = [m.from, m.to], long = Math.hypot(bx - ax, by - ay);
    if (m.figure === "rect") return [[[ax, ay], [bx, ay], [bx, by], [ax, by], [ax, ay]]];
    if (m.figure === "ellipse") return [Array.from({ length: 49 }, (_, i) => { const t = i * Math.PI / 24; return [(ax + bx) / 2 + (bx - ax) / 2 * Math.cos(t), (ay + by) / 2 + (by - ay) / 2 * Math.sin(t)]; })];
    if (m.figure === "line" || !long) return [[m.from, m.to]];
    const k = Math.min(3 * m.width + 4, long) / long, x = (ax - bx) * k, y = (ay - by) * k;
    return [[m.from, m.to], [[bx + x * LEAN[0] - y * LEAN[1], by + y * LEAN[0] + x * LEAN[1]], m.to, [bx + x * LEAN[0] + y * LEAN[1], by + y * LEAN[0] - x * LEAN[1]]]];
  }

  // a drawing's lines or a text's, over the page as large as it is
  function lines(m, { w, h }) {
    // the page writes no attributes by hand (app/core's audit.rs): by each element's own properties
    const make = (name, style) => {
      const e = document.createElementNS("http://www.w3.org/2000/svg", name);
      Object.assign(e.style, style);
      return e;
    };
    const over = make("svg", {});
    over.ariaHidden = "true";
    Object.assign(over.viewBox.baseVal, { width: w, height: h });
    const long = (value) => Object.assign(over.createSVGLength(), { value });
    if (m.kind === "stamp") {
      const half = m.frame / 2, frame = make("rect", { fill: "none", stroke: m.color, strokeWidth: m.frame, strokeLinejoin: "round" });
      for (const [k, v] of Object.entries({ x: m.spot[0] + half, y: m.spot[1] + half, width: m.wide - m.frame, height: m.tall - m.frame })) frame[k].baseVal.value = v;
      over.append(frame, ...m.rows.map(([text, size, x, y, wide]) => {
        const row = Object.assign(make("text", { fill: m.color, stroke: m.color, strokeWidth: size * m.bold, fontSize: `${size}px` }), { textContent: text });
        row.x.baseVal.appendItem(long(m.spot[0] + x));
        row.y.baseVal.appendItem(long(m.spot[1] + y));
        if (wide) {
          row.textLength.baseVal.value = wide;
          row.lengthAdjust.baseVal = SVGTextContentElement.LENGTHADJUST_SPACINGANDGLYPHS;
        }
        return row;
      }));
      return over;
    }
    if (m.kind === "shape" && (m.figure === "rect" || m.figure === "ellipse")) {
      const [l, r] = [m.from[0], m.to[0]].sort((a, b) => a - b), [t, b] = [m.from[1], m.to[1]].sort((a, b) => a - b);
      const shape = make(m.figure, { fill: "none", stroke: m.color, strokeWidth: m.width });
      const as = m.figure === "rect" ? { x: l, y: t, width: r - l, height: b - t } : { cx: (l + r) / 2, cy: (t + b) / 2, rx: (r - l) / 2, ry: (b - t) / 2 };
      for (const [k, v] of Object.entries(as)) shape[k].baseVal.value = v;
      over.append(shape);
      return over;
    }
    over.append(...m.kind === "text" ? m.rows.map(([text, wide], i) => {
      const row = Object.assign(make("text", { fill: m.color, fontSize: `${m.size}px` }), { textContent: text });
      row.x.baseVal.appendItem(long(m.spot[0] + PAD));
      row.y.baseVal.appendItem(long(m.spot[1] + PAD + m.size * (RISE + i * PITCH)));
      if (wide) {
        row.textLength.baseVal.value = wide;
        row.lengthAdjust.baseVal = SVGTextContentElement.LENGTHADJUST_SPACINGANDGLYPHS;
      }
      return row;
    }) : traced(m).map((l) => {
      const line = make("polyline", { fill: "none", stroke: m.color, strokeWidth: m.width, strokeLinecap: "round", strokeLinejoin: "round" });
      // a single point is drawn as a line to itself: a dot
      longer(over, line, l.length > 1 ? l : [l[0], l[0]]);
      return line;
    }));
    return over;
  }

  // a box of words marked: filled, or with its line
  const strip = (kind, b, size, color) => kind in LINES
    ? el("i", { className: "pdfv-lined", style: place(b, size) }, el("b", { style: `top:${(LINES[kind] - THICK / 2) * 100}%;height:${THICK * 100}%;background:${color}` }))
    : el("i", { style: `${place(b, size)};background:${color}` });

  function draw(page) {
    const p = near.get(page);
    if (!p) return;
    const focused = p.layer.contains(document.activeElement) && document.activeElement !== p.layer;
    p.layer.replaceChildren(...on(page).map((of) => {
      const m = p.moved?.of === of ? { ...of, ...p.moved.to } : of;
      const says = Boolean((!worded(m) && m.text) || talk(m).length);
      const looked = told?.page === page && told.at === placeOf(m);
      const mark = el("div", { className: `pdfv-mark${says ? " pdfv-says" : ""}${carried(m) ? " pdfv-held" : ""}${looked ? " pdfv-told" : ""}` }, m.kind === "note"
        ? el("i", { className: "pdfv-sign", style: `${place(area(m)[0], p.size)};background:${m.color}` }, icon("comment"))
        : m.kind === "picture" ? el("i", { className: "pdfv-framed", style: place(area(m)[0], p.size) }, shownAs(m, p.imgs))
        : m.kind === "kept" ? el("i", { className: m.mixed ? "" : "pdfv-framed", style: place(area(m)[0], p.size) }, m.was || p.moved?.of === of ? shownAs(m, p.imgs) : null)
        : !spans(m.kind) ? [lines(m, p.size), el("i", { style: place(area(m)[0], p.size) })]
        : m.boxes.map((b) => strip(m.kind, b, p.size, m.color)), of === picked ? ends(m).map(([x, y]) => el("b", { className: "pdfv-end", style: `left:${x / p.size.w * 100}%;top:${y / p.size.h * 100}%` })) : null);
      if (says && !marking) mark.addEventListener("click", () => write(of));
      if (says || marking) {
        Object.assign(mark, { role: "button", tabIndex: 0, ariaPressed: marking ? String(of === picked) : null,
          ariaLabel: `${called(m)} on page ${page + 1}${m.text ? `: ${m.text}` : ""}` });
        mark.addEventListener("keydown", (e) => {
          if (e.target !== mark || (e.key !== "Enter" && e.key !== " ")) return;
          e.preventDefault();
          e.stopPropagation();
          open1(of);
        });
      }
      if (looked && told.fresh) { told.fresh = false; setTimeout(() => mark.focus({ preventScroll: true }), 0); }
      return mark;
    }), ...(p.over ?? []).map((b) => { const over = strip(tool, b, p.size, chosen[kindOf(tool)]); over.classList.add("pdfv-over"); return over; }), ...(p.making ? [lines(p.making, p.size)] : []));
    if (focused) (p.layer.querySelector('[aria-pressed="true"]') ?? p.layer).focus({ preventScroll: true });
    p.layer.tabIndex = marking ? 0 : -1;
    p.layer.ariaLabel = !marking ? null : tool === "draw" ? `Page ${page + 1}. Drawing takes a mouse, a pen or a finger.`
      : cornered(tool) ? `Page ${page + 1}. Enter puts a ${tool} there. Arrow keys move the one picked, with Shift its end.`
      : `Page ${page + 1}. Arrow keys go from word to word, with Shift over several. Enter ${spans(tool) ? { highlight: "highlights", underline: "underlines", strike: "strikes out" }[tool] : `puts a ${tool === "sign" ? "signature" : tool} there`}.`;
  }

  function show() {
    near.forEach((_, page) => { draw(page); undress(page); });
    undoes.disabled = saving || !before.length;
    saves.disabled = saving || !holds();
    leaves.disabled = saving;
    const label = holds() ? "Cancel" : "Done";
    if (leaves.label !== label) leaves.label = label;
    name.textContent = TOOLS.find((t) => t.key === tool).label;
    picks.hidden = !picked;
    deletes.hidden = Boolean(picked?.stays);
    const kind = picked?.kind ?? kindOf(tool), inks = kind === "highlight" || kind === "note" ? COLORS : INKS;
    colors.hidden = kind === "picture" || kind === "kept" || Boolean(picked?.stays);
    if (colors.tabs !== inks) colors.tabs = inks;
    if (colors.active !== chosen[kind]) colors.active = chosen[kind];
    figures.hidden = tool !== "shape" || picked?.kind === "kept" || Boolean(picked?.stays);
    widths.hidden = !(kind in wide) || Boolean(picked?.stays);
    if (figures.value !== figure) figures.value = figure;
    // another program's line can be of any width
    const line = String(picked?.width ?? wide[kind]);
    if (kind in wide && widths.value !== line) {
      widths.options = WIDTHS.some((w) => w.value === line) ? WIDTHS : [...WIDTHS, { value: line, label: `${line} points` }];
      widths.value = line;
    }
    writes.hidden = worded(picked ?? {}) && !talk(picked).length;
    said.textContent = saving ? "Saving…" : picked ? about(picked) || picked.text || `${called(picked)} picked` : HOW[tool];
    pages.classList.toggle("pdfv-draws", marking);
    pages.classList.toggle("pdfv-inks", marking && strokes());
    pages.inert = saving;
  }

  // what a person cannot do with a mark of another program, and why
  const about = (m) => m.stays ? `${called(m)}: ${m.stays}` : m.kind === "kept" ? `${called(m)}, from another program: drag it to move it${m.grows ? ", or a corner to change its size" : ""}. Its look stays as it is.` : "";

  function change(next, pickedNow = null) {
    before.push(now);
    now = next;
    picked = pickedNow;
    wrong.replaceChildren();
    show();
  }

  function pick(m) {
    picked = m;
    if (m?.kind === "shape") figure = m.figure;
    // its picture is at hand when it is dragged
    if (m?.kind === "kept" && !m.stays && near.has(m.page)) shownAs(m, near.get(m.page).imgs);
    if (m && [...COLORS, ...INKS].some((c) => c.key === m.color)) chosen[m.kind] = m.color;
    show();
  }

  const without = (m) => m.at === undefined ? { ...now, fresh: now.fresh.filter((f) => f !== m) } : { ...now, gone: [...now.gone, m] };

  function put(page, boxes) {
    if (boxes.length) change({ ...now, fresh: [...now.fresh, { page, kind: tool, color: chosen[tool], boxes, text: "" }] });
  }

  // `m` with some of it other, and the talk about it as `then` makes it. A mark of the file stays itself, with what else it holds
  function alter(m, props, then = (next) => next) {
    const { at, ...rest } = m;
    const other = { ...rest, ...props, was: at === undefined ? m.was : m };
    const next = without(m);
    change(then({ ...next, fresh: [...next.fresh, other] }), m === picked ? other : null);
  }

  // where on the page a mark is
  function area(m) {
    if (m.kind === "note") return [[m.spot[0], m.spot[1], m.spot[0] + SIGN, m.spot[1] + SIGN]];
    if (worded(m)) return [[m.spot[0], m.spot[1], m.spot[0] + m.wide, m.spot[1] + m.tall]];
    if (m.kind === "kept") return [[...m.from, ...m.to]];
    if (m.kind !== "draw" && !cornered(m.kind)) return m.boxes;
    const b = [Infinity, Infinity, -Infinity, -Infinity], by = (m.width ?? 0) / 2;
    for (const [x, y] of traced(m).flat()) { b[0] = Math.min(b[0], x - by); b[1] = Math.min(b[1], y - by); b[2] = Math.max(b[2], x + by); b[3] = Math.max(b[3], y + by); }
    return [b];
  }

  const within = (m, [x, y]) => area(m).some(([l, t, r, b]) => x >= l && x <= r && y >= t && y <= b);

  // whether a place is on a mark: near a line of a drawing, or in its boxes
  function hits(m, [x, y], near) {
    if (m.kind !== "draw" && m.kind !== "shape" && !m.lines?.length) return within(m, [x, y]);
    return traced(m).some((line) => line.some(([ax, ay], i) => {
      const [bx, by] = line[i + 1] ?? [ax, ay];
      const long = (bx - ax) ** 2 + (by - ay) ** 2;
      const on = long ? Math.max(0, Math.min(1, ((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / long)) : 0;
      return Math.hypot(x - ax - on * (bx - ax), y - ay - on * (by - ay)) <= (m.width ?? 2) / 2 + near;
    }));
  }

  // the places a picked shape is held by, the last of them the end the keys move
  const ends = ({ kind, figure: of, from, to, grows, stays }) => stays || !(cornered(kind) || grows) ? [] : of === "line" || of === "arrow" ? [from, to] : [from, [to[0], from[1]], [from[0], to[1]], to];
  // a picture with a corner elsewhere, as wide for its height as it was, on the page
  function larger(m, end, [x, y], { w, h }) {
    const [ax, ay] = ends(m)[3 - end], right = end & 1, down = end & 2;
    const ratio = (m.to[0] - m.from[0]) / (m.to[1] - m.from[1]);
    const most = Math.min(right ? w - ax : ax, (down ? h - ay : ay) * ratio);
    const least = LEAST * Math.max(1, ratio);
    const wide = Math.max(Math.min(Math.max(right ? x - ax : ax - x, (down ? y - ay : ay - y) * ratio), most), least), high = wide / ratio;
    const [l, t] = [right ? ax : ax - wide, down ? ay : ay - high];
    return { from: [l, t], to: [l + wide, t + high] };
  }
  // `m` with one of these elsewhere
  function drawnOut(m, end, [x, y]) {
    if (m.figure === "line" || m.figure === "arrow") return end ? { from: m.from, to: [x, y] } : { from: [x, y], to: m.to };
    return { from: [end & 1 ? m.from[0] : x, end & 2 ? m.from[1] : y], to: [end & 1 ? x : m.to[0], end & 2 ? y : m.to[1]] };
  }
  // straight across, up or halfway between; as high as wide
  function even(of, [ax, ay], [x, y], { w, h }) {
    let [dx, dy] = [x - ax, y - ay];
    if (of === "line" || of === "arrow") {
      const long = Math.hypot(dx, dy), turn = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * Math.PI / 4;
      [dx, dy] = [long * Math.cos(turn), long * Math.sin(turn)];
    } else {
      const by = Math.max(Math.abs(dx), Math.abs(dy));
      [dx, dy] = [by * (Math.sign(dx) || 1), by * (Math.sign(dy) || 1)];
    }
    // shorter, where the page ends
    const room = (from, by, most) => by > 0 ? (most - from) / by : by < 0 ? from / -by : Infinity;
    const k = Math.min(1, room(ax, dx, w), room(ay, dy, h));
    return [ax + dx * k, ay + dy * k].map((v) => Math.round(v * 10) / 10);
  }

  // what the tool in hand drags about
  const carried = (m) => m.stays ? false : m.kind === "kept" ? m === picked : cornered(tool) ? m.kind === tool : tool === "sign" ? m.kind === "draw" : held(m) && m.kind === tool;
  const held = (m) => m.kind === "note" || worded(m);
  // its words stand on the page itself
  const worded = (m) => m.kind === "text" || m.kind === "stamp" || m.worded;
  function open1(m) {
    if (!marking || (held(m) && m.kind !== "kept" && !m.stays)) write(m); else pick(m === picked ? null : m);
  }

  // a mark's words, to read, and while the person marks to write. `fresh`: it is not on the page yet
  // `replies`: to answer it
  function write(m, fresh = false, replies = false) {
    const locked = Boolean(m.stays);
    if (marking && m.kind === "stamp" && !locked) { press(m, fresh); return; }
    const field = marking && !locked ? el("c-field", { label: "Text", lines: 5, maxlength: 20000, value: m.text }) : null;
    const sizes = marking && !locked && m.kind === "text" ? el("c-tabs", { tabs: SIZES, active: m.size, ariaLabel: "Size" }) : null;
    const paints = marking && !locked && m.kind !== "kept" && held(m) ? el("c-tabs", { tabs: m.kind === "text" ? INKS : COLORS, active: m.color, ariaLabel: "Colour" }) : null;
    // one of the file can be answered, unless its words are the page's own
    const reply = marking && !fresh && !worded(m) && placeOf(m) !== undefined ? el("c-field", { label: "Answer", lines: 3, maxlength: 20000 }) : null;
    const dropped = new Set();
    const line = (by, text) => el("p", { className: "c-popup-text pdfv-line" }, by ? el("b", { text: `${by}: ` }) : null, text);
    const answers = talk(m).map((a) => {
      const row = el("div", { className: "pdfv-answer" }, line(a.by, a.text));
      if (reply && !locked) row.append(el("c-iconbutton", { label: "Delete this answer", icon: "trash", size: "small", onclick: () => { dropped.add(a); row.remove(); (reply ?? p.el).focus(); } }));
      return row;
    });
    const talked = (next) => ({ ...next, gone: [...next.gone, ...[...dropped].filter((a) => a.at !== undefined).map((a) => ({ page: m.page, at: a.at }))],
      said: [...next.said.filter((a) => !dropped.has(a)), ...(reply?.value.trim() ? [{ page: m.page, to: placeOf(m), text: reply.value.trim() }] : [])] });
    const done = async () => {
      const text = !field ? m.text : m.kind === "text" ? field.value.trimEnd() : field.value.trim();
      const color = paints?.active ?? m.color;
      if (paints) chosen[m.kind] = color;
      if (sizes && text.trim()) {
        // its lines as they will be in the file, or why not
        const props = { text, color, size: letters = sizes.active };
        try {
          Object.assign(props, await ask({ do: "lay", page: m.page, x: m.spot[0], text, size: letters }));
        } catch (e) {
          field.error = String(e);
          return;
        }
        if (!p.el.isConnected) return;
        p.close();
        if (fresh) change({ ...now, fresh: [...now.fresh, { ...m, ...props }] }); else if (text !== m.text || letters !== m.size || color !== m.color) alter(m, props); else show();
        return;
      }
      p.close();
      if (sizes) { if (!fresh) change(without(m)); return; }
      if (fresh) { if (text) change({ ...now, fresh: [...now.fresh, { ...m, text, color }] }); } else if (text !== m.text || color !== m.color) alter(m, { text, color }, talked);
      else if (dropped.size || reply?.value.trim()) change(talked(now), picked);
    };
    const acts = marking ? [
      ...(fresh || locked ? [] : [button("Delete", () => { p.close(); change(without(m)); })]),
      button("Cancel", () => p.close()),
      button(fresh ? "Add" : locked ? "Answer" : "Change", done, "primary")]
      : onAnswer && !worded(m) ? [button("Answer", () => { p.close(); onAnswer(m); }, "primary")] : null;
    const p = popup({ title: held(m) ? called(m) : "Comment", className: "small",
      body: el("div", {}, field ?? line(m.by, m.text), sizes, paints, answers, reply), foot: acts });
    (replies && reply || field || reply)?.focus();
  }

  // a stamp's words, its size and colour. A new one goes with its middle where the click was
  function press(m, fresh) {
    const [first, ...more] = m.text.split("\n");
    const field = el("c-field", { label: "Words", maxlength: 60, value: fresh ? stamped.words : first });
    const ready = el("div", { className: "pdfv-ready" }, STAMPS.map((s) => button(s, () => { field.value = s.toUpperCase(); })));
    const date = more.join("\n") || today();
    const dated = el("c-check", { label: `With ${date} under it`, checked: fresh ? stamped.dated : more.length > 0 });
    const sizes = el("c-tabs", { tabs: PRESSES, active: fresh ? stamped.size : m.size, ariaLabel: "Size" });
    const paints = el("c-tabs", { tabs: INKS, active: fresh ? chosen.stamp : m.color, ariaLabel: "Colour" });
    const done = async () => {
      const words = field.value.trim(), size = sizes.active ?? m.size, color = paints.active ?? m.color;
      if (!words) { field.error = "Write what the stamp says."; return; }
      const props = { text: dated.checked ? `${words}\n${date}` : words, color, size };
      try {
        Object.assign(props, await ask({ do: "lay", page: m.page, stamp: true, text: props.text, size }));
      } catch (e) {
        field.error = String(e);
        return;
      }
      if (!p.el.isConnected) return;
      p.close();
      stamped = { words, dated: dated.checked, size };
      chosen.stamp = color;
      const { w, h } = near.get(m.page)?.size ?? { w: Infinity, h: Infinity };   // scrolled far away meanwhile
      const middle = fresh ? m.spot : [m.spot[0] + m.wide / 2, m.spot[1] + m.tall / 2];
      props.spot = [[w, props.wide], [h, props.tall]].map(([most, long], i) => Math.round(Math.max(0, Math.min(middle[i] - long / 2, most - long)) * 100) / 100);
      if (fresh) change({ ...now, fresh: [...now.fresh, { ...m, ...props }] });
      else if (props.text !== m.text || size !== m.size || color !== m.color) alter(m, props); else show();
    };
    field.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); done(); } });
    const p = popup({ title: "Stamp", className: "small", body: el("div", {}, field, ready, dated, sizes, paints), foot: [
      ...(fresh ? [] : [button("Delete", () => { p.close(); change(without(m)); })]),
      button("Cancel", () => p.close()),
      button(fresh ? "Add" : "Change", done, "primary")] });
    field.focus();
  }

  // the person's signature, drawn large, to be put with its foot at a place
  function sign(page, x, y) {
    let drawn = [...signature.lines], line = null;
    const { w, h } = near.get(page).size, size = { w: 390, h: 150 };
    const pad = el("div", { className: "pdfv-pad", role: "img", ariaLabel: "Draw your signature here with a mouse, a pen or a finger" });
    const adds = button("Add", add, "primary"), clears = button("Clear", () => { drawn = []; ink(); });
    const wide = el("c-tabs", { tabs: PENS, active: signature.wide, ariaLabel: "Size" });
    const paints = el("c-tabs", { tabs: INKS, active: chosen.draw, ariaLabel: "Colour" });
    const all = () => line ? [...drawn, line] : drawn;
    function ink() {
      pad.replaceChildren(lines({ kind: "draw", lines: all(), color: paints.active, width: 3 }, size));
      adds.disabled = clears.disabled = !drawn.length;
    }
    const at = (e) => {
      const r = pad.getBoundingClientRect();
      return [(e.clientX - r.left) / r.width * size.w, (e.clientY - r.top) / r.height * size.h].map((v, i) => Math.round(Math.max(2, Math.min(v, (i ? size.h : size.w) - 2)) * 10) / 10);
    };
    pad.addEventListener("pointerdown", (e) => { if (!e.isPrimary || e.button !== 0) return; pad.setPointerCapture(e.pointerId); line = [at(e)]; ink(); });
    pad.addEventListener("pointermove", (e) => {
      if (!line || !e.isPrimary) return;
      const some = e.getCoalescedEvents?.() ?? [];
      for (const c of some.length ? some : [e]) { const [px, py] = at(c), [lx, ly] = line.at(-1); if (Math.hypot(px - lx, py - ly) >= 1) line.push([px, py]); }
      ink();
    });
    const end = () => { if (line) { drawn = all(); line = null; ink(); } };
    pad.addEventListener("pointerup", end);
    pad.addEventListener("pointercancel", end);
    paints.addEventListener("change", ink);
    ink();
    function add() {
      const m = { page, kind: "draw", width: 1.5, color: paints.active, lines: drawn, text: "" };
      signature = { lines: drawn, wide: wide.active };
      chosen.draw = m.color;
      const [l, t, r, b] = area({ ...m, width: 0 })[0];
      // as wide as was chosen, unless it is tall, and all of it on the page
      const by = Math.min(wide.active / Math.max(r - l, 1), wide.active / 2 / Math.max(b - t, 1), (w - 4) / Math.max(r - l, 1), (h - 4) / Math.max(b - t, 1));
      const long = (r - l) * by, tall = (b - t) * by;
      const left = Math.max(2, Math.min(x - long / 2, w - long - 2)), top = Math.max(2, Math.min(y - tall, h - tall - 2));
      p.close();
      change({ ...now, fresh: [...now.fresh, { ...m, lines: drawn.map((of) => of.map(([px, py]) => [left + (px - l) * by, top + (py - t) * by].map((v) => Math.round(v * 100) / 100))) }] });
    }
    const p = popup({ title: "Your signature", className: "small", body: el("div", {}, pad, wide, paints), foot: [clears, button("Cancel", () => p.close()), adds] });
  }

  // a picture with its middle at a place: a dot of it as large as one of the window, but no more than half the page
  function photo(page, x, y, { picture: which, w: wide, h: high }) {
    const { w, h } = near.get(page)?.size ?? {};
    if (!w) return;   // scrolled far away meanwhile
    const by = Math.max(Math.min(0.75, w / 2 / wide, h / 2 / high), LEAST / Math.min(wide, high));
    const [l, t] = [[x, wide * by, w], [y, high * by, h]].map(([at, long, most]) => Math.round(Math.max(0, Math.min(at - long / 2, most - long)) * 100) / 100);
    const m = { page, kind: "picture", picture: which, color: "#000000", from: [l, t], to: [l + wide * by, t + high * by], text: "" };
    change({ ...now, fresh: [...now.fresh, m] }, m);
  }

  // `m` moved by so much, inside its page
  function shifted(m, dx, dy, { w, h }) {
    const [l, t, r, b] = area(m)[0];
    const inside = (by, from, to, most) => Math.max(-from, Math.min(by, most - to));
    const x = inside(dx, l, r, w), y = inside(dy, t, b, h);
    const on = ([px, py]) => [Math.round((px + x) * 100) / 100, Math.round((py + y) * 100) / 100];
    if (m.kind === "kept") return { from: on(m.from), to: on(m.to), lines: m.lines.map((line) => line.map(on)) };
    if (cornered(m.kind)) return { from: on(m.from), to: on(m.to) };
    return m.kind === "draw" ? { lines: m.lines.map((line) => line.map(on)) } : { spot: on(m.spot) };
  }

  // a note, a text or a signature begun at a place
  function begin(page, x, y) {
    const { w, h } = near.get(page).size;
    if (tool === "sign") { sign(page, x, y); return; }
    if (tool === "picture") { choosePicture(ask, (got) => photo(page, x, y, got)); return; }
    if (tool === "stamp") { write({ page, kind: "stamp", spot: [x, y], text: "" }, true); return; }
    if (tool === "text") {
      // the line where the click was
      write({ page, kind: "text", color: chosen.text, size: letters, spot: [Math.max(0, Math.min(x, w - letters) - PAD), Math.max(0, Math.min(y - letters / 2, h - 2 * letters))], text: "" }, true);
      return;
    }
    const on = (v, most) => Math.max(0, Math.min(v - SIGN / 2, most - SIGN));
    write({ page, kind: "note", color: chosen.note, spot: [on(x, w), on(y, h)], text: "" }, true);
  }

  function remove() {
    if (!saving && picked && !picked.stays) change(without(picked));
  }

  function undo() {
    if (saving || !before.length) return;
    now = before.pop();
    picked = null;
    show();
  }

  colors.addEventListener("change", (e) => {
    const color = chosen[picked?.kind ?? kindOf(tool)] = e.detail;
    if (!picked || picked.color === color) { show(); return; }
    alter(picked, { color });
  });
  // the one put on next; the one picked stays as it is
  figures.addEventListener("change", () => { figure = figures.value; picked = null; show(); });
  widths.addEventListener("change", () => {
    const width = wide[picked?.kind ?? tool] = Number(widths.value);
    if (picked && picked.width !== width) alter(picked, { width }); else show();
  });
  // what is put on the page from here on
  function use(key) {
    if (saving) return;
    tool = key;
    picked = null;
    show();
  }

  // the words of a page, asked for once: [[left, top, right, bottom, run]]
  function words(page) {
    const p = near.get(page);
    p.words ??= ask({ do: "words", page }).then((r) => { p.read = r.words; }).catch(() => { p.words = null; });
  }

  function hand(page, p) {
    const { layer, size } = p;
    const at = (e) => {
      const r = layer.getBoundingClientRect();
      return [(e.clientX - r.left) / r.width * size.w, (e.clientY - r.top) / r.height * size.h];
    };
    // the boxes between two places: words, or on a page without any (a scan) what lies between
    const between = (from, to) => {
      if (!p.read) return [];
      if (p.read.length) return boxed(p.read, nearest(p.read, ...from).at, nearest(p.read, ...to).at);
      return [[Math.min(from[0], to[0]), Math.min(from[1], to[1]), Math.max(from[0], to[0]), Math.max(from[1], to[1])]];
    };
    let down = null;
    let tapped = null;
    const end = () => { down?.ink?.remove(); down = null; p.over = p.moved = p.making = null; };
    const point = (spot) => spot.map((v, i) => Math.round(Math.max(0, Math.min(v, i ? size.h : size.w)) * 10) / 10);
    const scribble = (line) => ({ page, kind: "draw", color: chosen.draw, width: wide.draw, lines: [line], text: "" });
    const add = (line) => change({ ...now, fresh: [...now.fresh, scribble(line)] });
    const shaped = (from, to) => ({ page, kind: "shape", figure, color: chosen.shape, width: wide.shape, from, to, text: "" });
    const shape = (m) => change({ ...now, fresh: [...now.fresh, m] }, m);
    // a second finger: the two scroll, and what the first drew was not meant
    layer.addEventListener("pointerdown", (e) => {
      if (e.isPrimary || !down || !strokes()) return;
      down.ink?.remove();
      p.making = p.moved = null;
      draw(page);
      down = { scrolls: true, x: down.lastX ?? down.x, y: down.lastY ?? down.y };
    });
    layer.addEventListener("pointerdown", (e) => {
      if (!marking || saving || !e.isPrimary || e.button !== 0) return;
      const from = at(e);
      // what holds words is dragged elsewhere
      const reach = 8 * size.w / layer.clientWidth;
      const end = picked?.page === page && (picked.kind === "kept" || (cornered(tool) && picked.kind === tool)) ? ends(picked).findLastIndex(([x, y]) => Math.hypot(x - from[0], y - from[1]) <= reach) : -1;
      const moves = end >= 0 ? picked : on(page).findLast((m) => carried(m) && (m.kind === "shape" || m.lines?.length ? hits(m, from, 4) : within(m, from)));
      down = { x: e.clientX, y: e.clientY, from, draws: false, moves, end };
      p.cursor = null;
      layer.setPointerCapture(e.pointerId);
    });
    layer.addEventListener("pointermove", (e) => {
      if (!down || !e.isPrimary) return;
      if (down.scrolls) {
        pages.scrollBy({ left: down.x - e.clientX, top: down.y - e.clientY, behavior: "instant" });
        [down.x, down.y] = [e.clientX, e.clientY];
        return;
      }
      if (tool === "draw" && !down.moves) {
        [down.lastX, down.lastY] = [e.clientX, e.clientY];
        down.line ??= [point(down.from)];
        // the moves the browser took together; some say none
        const all = e.getCoalescedEvents?.() ?? [];
        for (const c of all.length ? all : [e]) {
          const [x, y] = point(at(c)), [lx, ly] = down.line.at(-1);
          if (Math.hypot(x - lx, y - ly) >= 0.7) down.line.push([x, y]);
        }
        if (down.line.length < 2) return;
        // the line alone is drawn as it grows
        if (!down.ink) layer.append(down.ink = lines(scribble(down.line), size));
        longer(down.ink, down.ink.firstChild, down.line);
        return;
      }
      if (down.moves) {
        if (!p.moved && Math.hypot(e.clientX - down.x, e.clientY - down.y) <= MOVED) return;
        const [x, y] = at(e);
        [down.lastX, down.lastY] = [e.clientX, e.clientY];
        if (down.end >= 0) {
          const { moves: m, end } = down, across = ends(m)[ends(m).length - 1 - end], to = point([x, y]);
          p.moved = { of: m, to: m.kind === "picture" || m.kind === "kept" ? larger(m, end, to, size) : drawnOut(m, end, e.shiftKey ? even(m.figure, across, to, size) : to) };
        } else p.moved = { of: down.moves, to: shifted(down.moves, x - down.from[0], y - down.from[1], size) };
        draw(page);
        return;
      }
      if (tool === "shape") {
        [down.lastX, down.lastY] = [e.clientX, e.clientY];
        if (!p.making && Math.hypot(e.clientX - down.x, e.clientY - down.y) <= MOVED) return;
        const from = point(down.from), to = point(at(e));
        p.making = shaped(from, e.shiftKey ? even(figure, from, to, size) : to);
        draw(page);
        return;
      }
      down.draws ||= spans(tool) && Math.hypot(e.clientX - down.x, e.clientY - down.y) > MOVED;
      if (down.draws) { p.over = between(down.from, at(e)); draw(page); }
    });
    layer.addEventListener("pointerup", (e) => {
      if (!down || !e.isPrimary) return;
      const { from, draws, line, scrolls } = down, { moved, making } = p;
      end();
      // both ends in one place, as off the page's edge, are no shape
      const one = making ?? (moved && moved.to.from ? moved.to : null);
      if (one?.from.every((v, i) => Math.abs(v - one.to[i]) < 0.5)) { draw(page); return; }
      if (making) { shape(making); return; }
      if (one) picked = moved.of;
      if (moved) { alter(moved.of, moved.to); return; }
      if (scrolls) return;
      if (line?.length > 1) { add(line); return; }
      tapped = draws ? null : from;
      if (draws) { put(page, between(from, at(e))); draw(page); }
    });
    // a click comes after all a finger sends, the last of which would close a popup opened before
    layer.addEventListener("click", () => {
      const from = tapped;
      tapped = null;
      if (!from || !marking || saving) return;
      const hit = on(page).findLast((m) => tool === "draw" ? m.kind === "draw" && hits(m, from, 1) : cornered(tool) ? hits(m, from, 4) : carried(m) ? within(m, from) : hits(m, from, 4));
      // one that can only be moved is picked for that, whatever is in hand
      if (hit && (cornered(tool) || hit.kind === "kept")) { pick(hit); return; }
      // beside the one picked: it is let go, and nothing is put there yet
      if (tool === "picture" && picked) { pick(null); return; }
      if (hit) { if (held(hit) && !hit.stays) pick(null); open1(hit); return; }
      if (held({ kind: tool }) || tool === "sign" || tool === "picture") { begin(page, ...from); return; }
      // a dot, as on an i
      if (tool === "draw") { add([point(from)]); return; }
      if (tool === "shape") { pick(null); return; }
      const word = p.read?.length ? nearest(p.read, ...from) : null;
      if (word && word.away < 3) put(page, boxed(p.read, word.at, word.at)); else pick(null);
    });
    // the page scrolled under a finger instead
    layer.addEventListener("pointercancel", () => { end(); draw(page); });
    layer.addEventListener("keydown", (e) => {
      const kept = picked?.kind === "kept" && picked.page === page && !picked.stays;
      if (!marking || saving || !(cornered(tool) || kept)) return;
      const by = { ArrowRight: [1, 0], ArrowLeft: [-1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      if (by && kept && e.shiftKey && !picked.grows) return;
      if (by && (kept || (picked?.kind === tool && !picked.stays && picked.page === page))) {
        const [dx, dy] = by.map((v) => v * 5);
        const next = e.shiftKey && (kept || tool === "picture") ? larger(picked, 3, [picked.to[0] + dx + dy, -Infinity], size) : e.shiftKey ? { to: point([picked.to[0] + dx, picked.to[1] + dy]) } : shifted(picked, dx, dy, size);
        if (!next.to.every((v, i) => v === (next.from ?? picked.from)[i])) alter(picked, next);
      } else if (e.key === "Enter" && e.target === layer && cornered(tool)) {
        const [x, y] = [size.w / 2, Math.min(size.h, Math.max(0, seen()))];
        if (tool === "picture") begin(page, x, y);
        else shape(shaped(point([x - 50, y - 25]), point([x + 50, y + 25])));
      } else return;
      e.preventDefault();
      e.stopImmediatePropagation();
    });
    // the middle of what is seen of the page, from its top
    const seen = () => {
      const r = layer.getBoundingClientRect(), v = pages.getBoundingClientRect();
      return ((Math.max(r.top, v.top) + Math.min(r.bottom, v.bottom)) / 2 - r.top) / r.height * size.h;
    };
    layer.addEventListener("keydown", (e) => {
      if (!marking || e.target !== layer || strokes() || tool === "picture") return;
      if (e.key === "Enter" && (held({ kind: tool }) || tool === "sign")) {
        const [x, y] = p.over?.[0] ?? [SIGN, SIGN];
        e.preventDefault();
        end();
        begin(page, x, y + (tool === "text" ? letters / 2 : 0));
        return;
      }
      if (!p.read?.length) return;
      const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (step) {
        const to = p.cursor ? Math.min(p.read.length - 1, Math.max(0, p.cursor.to + step)) : 0;
        p.cursor = { from: e.shiftKey && p.cursor ? p.cursor.from : to, to };
        p.over = boxed(p.read, p.cursor.from, to);
        draw(page);
      } else if (e.key === "Enter" && p.over) {
        const { over } = p;
        end();
        put(page, over);
      } else return;
      e.preventDefault();
    });
    layer.addEventListener("blur", () => { if (!down && p.over) { p.over = null; draw(page); } });
  }

  const keys = (e) => {
    if (!marking || document.querySelector(".c-popup")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
    else if ((e.key === "Delete" || e.key === "Backspace") && picked) { e.preventDefault(); remove(); }
  };
  root.addEventListener("keydown", keys);

  const read = (page) => ask({ do: "marks", page }).then((r) => r.marks.map((m) => ({ ...m, page })));

  function load(box, page, size) {
    if (near.has(page)) return;
    const layer = el("div", { className: "pdfv-marks", role: "group" });
    const p = { layer, size, saved: [], words: null, read: null, over: null, cursor: null, imgs: new Map() };
    near.set(page, p);
    box.append(layer);
    hand(page, p);
    // what was taken off is still known by its place
    read(page).then((marks) => {
      if (closed || near.get(page) !== p) return;
      p.saved = marks.map((m) => now.gone.find((g) => g.page === page && g.at === m.at) ?? m);
      draw(page);
    }).catch(() => {}); // only a session that is gone has none, and then the page itself says so
    bared.set(page, bare(page).join("-"));
    if (marking) { words(page); draw(page); }
  }

  function unload(page) {
    near.get(page)?.layer.remove();
    near.delete(page);
    bared.delete(page);
    if (picked?.page === page) { picked = null; show(); }
  }

  function open(key, answered = null) {
    marking = true;
    told = null;
    tool = key;
    wrong.replaceChildren();
    pages.parentElement.before(bars);
    near.forEach((_, page) => words(page));
    show();
    if (answered) write(answered, false, true);
  }

  function tell(m) {
    const was = told;
    told = m && { page: m.page, at: m.at, fresh: true };
    for (const page of new Set([was?.page, told?.page])) if (near.has(page)) draw(page);
  }

  function stop() {
    marking = false;
    now = NONE;
    before = [];
    picked = null;
    bars.remove();
    show();
    onDone();
  }

  // `then`: what the person goes on to
  function leave(then) {
    if (saving) return;
    if (!holds()) { stop(); then?.(); return; }
    confirmPopup({ title: "Discard your changes?", text: "The marks stay as they were when you last saved.", yes: "Discard", onyes: async () => { stop(); then?.(); } });
  }

  async function save() {
    if (saving || !holds()) return;
    saving = true;
    picked = null;
    wrong.replaceChildren();
    show();
    let word = "";
    try {
      const { session, beside } = await ask({ do: "save", marks: {
        gone: now.gone.filter((g) => !now.fresh.some((m) => m.was === g)).map((g) => [g.page, g.at]),
        new: now.fresh.map((m) => ({ ...m, was: m.was?.at })),
        answers: now.said.filter((a) => !off(a.page, a.to) || now.fresh.some((m) => m.page === a.page && m.was?.at === a.to)).map((a) => [a.page, a.to, a.text]) } });
      if (closed) return;
      onSaved(session);
      // the pages' own pictures with what was moved in its place, before it goes from over them
      flat = true;
      await Promise.all([...near.keys()].map(undress));
      // the marks as the file has them now, all at once: nothing blinks
      const fresh = await Promise.all([...near.keys()].map(async (page) => [page, await read(page).catch(() => null)])); // the same: the session is gone
      // pictures too have other addresses now
      await Promise.all(fresh.flatMap(([page, marks]) => (marks ?? []).filter((m) => m.kind === "picture" && near.has(page))
        .map((m) => shownAs(m, near.get(page).imgs).decode().catch(() => {})))); // one that cannot be shown is not waited for
      if (closed) return;
      for (const [page, marks] of fresh) if (marks && near.has(page)) near.get(page).saved = marks;
      now = NONE;
      before = [];
      word = "Saved";
      if (beside) wrong.replaceChildren(el("c-notice", { text: "Another device changed this file too. Both versions are kept in Files." }));
    } catch (e) {
      if (closed) return;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
    saving = flat = false;
    show();
    if (word) said.textContent = word;
  }

  return { bare, load, unload, open, use, tell, holds, leave, lay() { near.clear(); }, close() { closed = true; root.removeEventListener("keydown", keys); bars.remove(); } };
}

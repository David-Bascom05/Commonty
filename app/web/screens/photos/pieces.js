// What is put on a picture, words and stickers, in collages and in Markup
// (docs/design/photos.md): one piece of code for both. Each is drawn by the
// device (commonty-photos-pieces), so it has the same pixels as the file.
"use strict";

import "../../kit/button.js";
import "../../kit/field.js";
import "../../kit/tabs.js";
import "../../kit/toggle.js";
import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { iconButton } from "../../shared/photo/parts.js";

// read when one is opened: no first screen has one
export const popover = async (...all) => (await import("../../kit/popover.js")).popover(...all);

adopt("ph-pieces", `
.pc-row { display: flex; align-items: center; justify-content: center; gap: 4px; flex-wrap: wrap; min-width: 0; }
.pc-text { width: 220px; } .pc-text textarea { min-height: 40px; max-height: 88px; resize: none; padding: 9px 12px; line-height: 20px; }
.pc-font { max-width: 150px; } .pc-font button { min-width: 0; } 
.pc-chip { position: relative; width: 28px; height: 28px; margin: 0 6px; flex: none; border: 2px solid var(--ink); border-radius: 50%; cursor: pointer; }
.pc-chip.none { background: linear-gradient(135deg, transparent 47%, var(--danger) 47% 53%, transparent 53%); }
.pc-style { width: 272px; } .pc-style .pc-line { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 32px; font: 600 var(--t-sm) var(--sans); }
.pc-style .pc-line > span:first-child { flex: 1; }
@media (max-width: 720px) { .pc-style { max-height: 42vh; overflow-y: auto; } .pc-style > *, .pc-style c-tabs { flex: none; } } /* the words are seen while they change */
.pc-cut { display: flex; flex-direction: column; gap: 12px; width: 220px; } .pc-cut-look { display: grid; place-items: center; height: 180px; } .pc-cut-look img { max-width: 100%; max-height: 180px; } .pc-cut > c-button { align-self: end; } .pc-cut .pc-line { display: flex; align-items: center; justify-content: space-between; font: 600 var(--t-sm) var(--sans); }
.pc-styles { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; width: 300px; }
.pc-styles button, .pc-stickers button { position: relative; display: grid; place-items: center; padding: 6px; border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--panel); cursor: pointer; overflow: hidden; }
.pc-styles button { height: 64px; } .pc-styles img { max-width: 100%; max-height: 52px; }
.pc-stickers { display: flex; gap: 6px; overflow-x: auto; scrollbar-width: none; max-width: min(720px, 100%); }
.pc-stickers button { flex: none; width: 60px; height: 60px; } .pc-stickers img { width: 46px; height: 46px; object-fit: contain; }
.pc-stickers h3 { flex: none; align-self: center; margin: 0 2px 0 8px; font: 600 var(--t-xs) var(--sans); color: var(--ink-3); }
.pc-stickers button:hover, .pc-styles button:hover { border-color: var(--edge); background: var(--picked); }
`);

const ask = (action) => window.__TAURI__.core.invoke("photos", { action });
export const newPieceId = () => `n${[...crypto.getRandomValues(new Uint8Array(6))].map((b) => b.toString(16).padStart(2, "0")).join("")}`;

// Pictures of pieces, drawn once for what they look like and not for where
// they are: turned here, so that one is turned under the finger
const made = new Map();
const MOST = 300;
const look = ({ kind, opacity, mirror, at, id, z, locked, by, ...what }) => ({ id: "x", kind, opacity, mirror, at: { x: 0, y: 0, w: at.w, h: at.h }, ...what });
// { src, left, top, width, height } in the pixels of a page whose shorter side is `side`
export function pieceDrawn(piece, side) {
  const key = `${side} ${JSON.stringify(look(piece))}`;
  if (!made.has(key)) {
    if (made.size >= MOST) made.delete(made.keys().next().value);
    made.set(key, ask({ do: "collagePiece", piece: look(piece), side }).then((d) => ({ ...d, src: d.png ? `data:image/png;base64,${d.png}` : "" })).catch((e) => { made.delete(key); throw e; }));
  }
  return made.get(key);
}
export const forgetPieces = () => made.clear();

// ---- words ----

export const plainWords = () => ({ text: "Your words", font: "inter", weight: 800, size: 0.1, color: "#FFFFFF", shadow: { color: "#00000099", y: 0.03, soft: 0.12 }, align: "middle", line: 1.15 }); // read on a photo of any colour
// styles to begin with; the person's own come before them
export const STYLES = [
  { name: "Plain", words: { font: "inter", weight: 700, color: "#1B2420" } },
  { name: "White", words: { font: "inter", weight: 800, color: "#FFFFFF", shadow: { color: "#00000099", y: 0.03, soft: 0.12 } } },
  { name: "Label", words: { font: "inter", weight: 600, color: "#FFFFFF", under: { color: "#1B2420", more: 0.25, round: 0.3 } } },
  { name: "Note", words: { font: "caveat", weight: 700, color: "#1B2420", under: { color: "#FFE27A", more: 0.3, round: 0.05 } } },
  { name: "Outline", words: { font: "anton", weight: 400, color: "#FFFFFF", outline: { color: "#1B2420", width: 0.07 } } },
  { name: "Sweet", words: { font: "pacifico", weight: 400, color: "#E5484D", outline: { color: "#FFFFFF", width: 0.09 }, shadow: { color: "#00000055", y: 0.05, soft: 0.1 } } },
  { name: "Poster", words: { font: "bebas-neue", weight: 400, color: "#F5B700", spacing: 0.05 } },
  { name: "Book", words: { font: "playfair-display", weight: 700, color: "#1B2420" } },
  { name: "Typed", words: { font: "courier-prime", weight: 400, color: "#1B2420", under: { color: "#F4EBDD", more: 0.25 } } },
];
// what a style sets, all of it, so that none of the last one is left
const styled = (w, s) => { const { outline, shadow, under, curve, spacing, ...rest } = w; return { ...rest, align: w.align, line: w.line, ...s, text: w.text, size: w.size }; };
export const styleOf = ({ font, weight, color, align, line, spacing, curve, outline, shadow, under }) => ({ font, weight, color, align, line, spacing, curve, outline, shadow, under });

// A colour's chip, its menu beside it. `none`: what takes the colour away
let recent = [];
export function colourChip({ label, color, oninput, onchange, none = null }) {
  const show = (c) => { chip.style.background = c ?? ""; chip.classList.toggle("none", !c); };
  const chip = el("button", { type: "button", className: "pc-chip", ariaLabel: label, title: label, onclick: async () => { // a colour itself: the kit has no such button
    const { colourMenu } = await import("../../kit/colour.js");
    let last = color ?? "#FFFFFF";
    const said = ({ color: c, alpha }) => (last = alpha < 1 ? c + Math.round(alpha * 255).toString(16).padStart(2, "0").toUpperCase() : c);
    const m = colourMenu({ color: last.slice(0, 7), alpha: last.length > 7 ? parseInt(last.slice(7), 16) / 255 : 1, recent,
      oninput: (v) => { show(said(v)); oninput(last); }, onchange: (v) => { show(said(v)); oninput(last); onchange(); } });
    const shut = await popover(chip, { label, side: "top", body: [m.el, none && color ? el("c-button", { label: "None", variant: "quiet", size: "small", onclick: () => { shut?.close(); show(null); none(); } }) : null],
      onclose: () => { color = last; recent = [last, ...recent.filter((c) => c !== last)].slice(0, 8); } });
  } });
  show(color);
  return chip;
}

const act = (label, name, onclick, key) => iconButton(label, name, onclick, { key });

// The tools of words that are picked. `get()` is the piece, `set(f, step)`
// changes it, `wrong` says what failed
export function wordsTools({ get, set, wrong, again }) {
  const w = get();
  const text = el("c-field", { className: "pc-text", label: "Words", bare: true, lines: 1, value: w.text, maxlength: 2000,
    oninput: () => { set((p) => { p.text = text.value; }, false); rows(); }, onchange: () => set(() => {}) });
  const rows = () => { const t = text.querySelector("textarea"); if (t) t.rows = Math.min(3, text.value.split("\n").length); };
  requestAnimationFrame(rows);
  const font = el("c-button", { className: "pc-font", label: w.font, variant: "secondary", size: "small", icon: "down", onclick: async () => {
    const { pickFont } = await import("../../shared/fonts/picker.js");
    pickFont(font, { value: get().font, text: get().text, fail: wrong, oncoming: (name) => { font.label = `${name}…`; }, onpick: async (id) => {
      const f = await named(id);
      set((p) => { p.font = id; if (f) p.weight = Math.min(f.weights[1], Math.max(f.weights[0], p.weight)); });
      font.label = f?.name ?? id;
    } });
  } });
  const named = async (id) => (await import("../../shared/fonts/fonts.js")).fontNamed(id);
  named(w.font).then((f) => { if (f) font.label = f.name; }, () => { /* its id says it well enough */ });
  const aligns = [["left", "Left"], ["middle", "Middle"], ["right", "Right"]];
  const align = el("c-tabs", { className: "pc-align", ariaLabel: "Lines", tabs: aligns.map(([key, label]) => ({ key, label })), active: w.align ?? "middle" });
  align.addEventListener("change", (e) => set((p) => { p.align = e.detail; }));
  const part = (p, k, d) => (p[k] ??= { ...d });
  const style = el("c-button", { label: "Style", size: "small", variant: "secondary", onclick: async () => {
    const f = await named(get().font).catch(() => null); // without it every weight is offered
    const slide = (label, min, max, step, read, write, more = {}) => el("c-slider", { label, min, max, step, value: read(get()), ...more, oninput: (e) => set((p) => write(p, e.detail), false), onchange: () => set(() => {}) });
    const pct = { format: (v) => `${Math.round(v * 100)} %` };
    // a colour, and how much of it once there is one
    const extra = (label, key, start, more) => {
      const line = el("div"), draw = () => {
        const on = Boolean(get()[key]);
        line.replaceChildren(el("div", { className: "pc-line" }, el("span", { text: label }),
          on ? colourChip({ label, color: get()[key].color, oninput: (c) => set((p) => { part(p, key, start).color = c; }, false), onchange: () => set(() => {}) }) : null,
          el("c-toggle", { label, checked: on, onchange: (e) => { set((p) => { if (e.detail) p[key] = { ...start }; else delete p[key]; }); draw(); } })), ...(on ? more() : []));
      };
      draw();
      return line;
    };
    popover(style, { label: "Style", side: "top", className: "pc-style", body: [
      align,
      f && f.weights[0] < f.weights[1] ? slide("Weight", f.weights[0], f.weights[1], f.between ? 10 : 100, (p) => p.weight, (p, v) => { p.weight = v; }) : null,
      slide("Between lines", 0.7, 2.5, 0.05, (p) => p.line ?? 1.2, (p, v) => { p.line = v; }, { reset: 1.15, format: (v) => v.toFixed(2) }),
      slide("Between letters", -0.1, 1, 0.01, (p) => p.spacing ?? 0, (p, v) => { p.spacing = v; }, { from: 0, reset: 0, ...pct }),
      slide("Curve", -1, 1, 0.02, (p) => p.curve ?? 0, (p, v) => { p.curve = Math.abs(v) < 0.03 ? 0 : v; }, { from: 0, reset: 0, ...pct }),
      extra("Outline", "outline", { color: "#FFFFFF", width: 0.06 }, () => [slide("Width", 0.01, 0.25, 0.01, (p) => p.outline?.width ?? 0, (p, v) => { if (p.outline) p.outline.width = v; }, pct)]),
      extra("Shadow", "shadow", { color: "#00000099", x: 0, y: 0.04, soft: 0.1 }, () => [slide("Softness", 0, 0.5, 0.01, (p) => p.shadow?.soft ?? 0, (p, v) => { if (p.shadow) p.shadow.soft = v; }, pct)]),
      extra("Background", "under", { color: "#FFFFFF", more: 0.25, round: 0.2 }, () => [slide("Corners", 0, 1, 0.05, (p) => p.under?.round ?? 0, (p, v) => { if (p.under) p.under.round = v; }, pct)]),
      el("c-button", { label: "Keep this style", size: "small", variant: "quiet", icon: "plus", onclick: async () => {
        const name = (await named(get().font).catch(() => null))?.name ?? "Mine"; // it is told apart by its picture
        ask({ do: "stickerStyle", name: `${name} ${Date.now().toString(36).slice(-4)}`, words: { ...styleOf(get()), text: "", size: 0.1 } }).then(kept_, wrong);
      } }),
    ] });
  } });
  const styles = el("c-button", { label: "Styles", size: "small", variant: "secondary", onclick: () => pickStyle(styles, { text: get().text, wrong, onpick: (s) => { set((p) => { const to = styled(p, s); for (const k of Object.keys(p)) delete p[k]; Object.assign(p, to); }); again(); } }) });
  return [text, font, colourChip({ label: "Colour", color: w.color, oninput: (c) => set((p) => { p.color = c; }, false), onchange: () => set(() => {}) }), style, styles];
}

let mine = null; // { sets, own, styles }: the app's stickers, the person's own and their styles
const kept_ = (v) => { mine = v; };
export const stickersKept = async () => (mine ??= await ask({ do: "stickers" }));
export function forgetStickers() { mine = null; }

// each style drawn in itself
export function pickStyle(anchor, { text, onpick, wrong }) {
  stickersKept().then(async (k) => {
    const said = [...text.trim().split(/\s+/)[0] ?? ""].slice(0, 8).join("") || "Abc";
    const line = (s) => {
      const b = el("button", { type: "button", ariaLabel: s.name, title: s.name, onclick: () => { box?.close(); const { text: _, size: __, ...to } = s.words; onpick(JSON.parse(JSON.stringify(to))); } }); // a style's own picture: the kit has no tile
      pieceDrawn({ id: "x", kind: "words", at: { x: 0, y: 0 }, align: "middle", line: 1.15, ...s.words, text: said, size: 0.2, fit: 0.8 }, Math.round(120 * devicePixelRatio))
        .then((d) => b.append(el("img", { src: d.src, alt: "", width: d.width / devicePixelRatio })), wrong);
      return b;
    };
    const box = await popover(anchor, { label: "Styles", side: "top", body: el("div", { className: "pc-styles" }, ...k.styles.map(line), ...STYLES.map(line)) });
  }, wrong);
}

// ---- stickers ----

// the strip to pick one from: emoji, the person's own pictures, the app's sets.
// `put(what)`: { of, tall }
export function stickerStrip({ put, wrong }) {
  const list = el("div", { className: "pc-stickers", role: "group", ariaLabel: "Stickers" });
  const emoji = el("c-button", { label: "Emoji", icon: "smile", size: "small", variant: "secondary", onclick: async () => {
    const { pickEmoji } = await import("../../shared/emoji/picker.js");
    pickEmoji({ anchor: emoji, used: () => [], what: "Sticker", choose: (e) => emojiPicture(e).then(keepPicture).then(put, wrong), own: (e) => ownPicture(e.id).then(keepPicture).then(put, wrong) }).catch(wrong);
  } });
  const file = el("input", { type: "file", accept: "image/png,image/webp,image/jpeg,image/gif", hidden: true, onchange: () => { // the system's own question: a hidden file input
    const f = file.files[0];
    file.value = "";
    if (f) filePicture(f).then(keepPicture).then((s) => { mine = null; put(s); draw(); }, wrong);
  } });
  const add = el("c-button", { label: "Picture", icon: "plus", size: "small", variant: "secondary", onclick: () => file.click() });
  const draw = () => stickersKept().then((k) => {
    const one = (name, what) => {
      const b = el("button", { type: "button", ariaLabel: name, title: name, onclick: () => put(what) }); // a sticker's own picture: the kit has no tile
      pieceDrawn({ id: "x", kind: "sticker", at: { x: 0, y: 0, w: 1 / Math.max(1, what.tall) }, ...what }, Math.round(46 * devicePixelRatio)).then((d) => b.append(el("img", { src: d.src, alt: "" })), () => b.remove()); // one whose picture is not on this device is not offered
      return b;
    };
    const all = k.own.slice(0, 40).map((s) => {
      const b = one("Yours", { of: s.id, tall: s.tall });
      // what has it already keeps it
      import("../../kit/menu.js").then((m) => m.contextMenu(b, () => [{ label: "Remove from stickers", icon: "trash", onclick: () => ask({ do: "stickerForget", id: s.id }).then((to) => { mine = to; draw(); }, wrong) }]), wrong);
      return b;
    });
    if (all.length) all.unshift(el("h3", { text: "Yours" }));
    let set = "";
    for (const s of k.sets) {
      if (s.set !== set) all.push(el("h3", { text: (set = s.set) }));
      all.push(one(s.name.replaceAll("-", " "), { of: `set:${s.name}`, tall: 1 }));
    }
    list.replaceChildren(...all);
  }, wrong);
  draw();
  return [emoji, add, file, list];
}

async function keepPicture(canvas) {
  const s = await ask({ do: "stickerKeep", picture: canvas.toDataURL("image/png").split(",")[1] });
  mine = null;
  return { of: s.id, tall: s.tall };
}
// an emoji as this device's own font draws it, with nothing empty round it
async function emojiPicture(e) {
  const c = el("canvas", { width: 640, height: 640 }), g = c.getContext("2d", { willReadFrequently: true });
  g.font = `440px "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif`;
  g.textAlign = "center";
  g.textBaseline = "middle";
  g.fillText(e, 320, 330);
  const d = g.getImageData(0, 0, 640, 640).data;
  let [l, t, r, b] = [640, 640, 0, 0];
  for (let i = 3; i < d.length; i += 4) if (d[i] > 8) { const x = ((i - 3) / 4) % 640, y = Math.floor(i / 2560); l = Math.min(l, x); r = Math.max(r, x); t = Math.min(t, y); b = Math.max(b, y); }
  if (r <= l || b <= t) throw new Error("This device cannot draw that emoji.");
  const out = el("canvas", { width: r - l + 1, height: b - t + 1 });
  out.getContext("2d").drawImage(c, -l, -t);
  return out;
}
// one of the person's own emoji, kept as a picture: a photo or a collage given to
// somebody else, or outliving the emoji, still has it
async function ownPicture(id) {
  const { picture } = await import("../../shared/emoji/own.js");
  const src = await picture(id);
  if (!src) throw new Error("This emoji's picture cannot be read now.");
  const img = el("img", { alt: "", src });
  await img.decode();
  const k = Math.min(1, 1024 / Math.max(img.naturalWidth, img.naturalHeight)), c = el("canvas", { width: Math.max(1, Math.round(img.naturalWidth * k)), height: Math.max(1, Math.round(img.naturalHeight * k)) });
  c.getContext("2d").drawImage(img, 0, 0, c.width, c.height);
  return c;
}
async function filePicture(f) {
  const img = await createImageBitmap(f).catch(() => { throw new Error("This picture cannot be read."); });
  const k = Math.min(1, 1024 / Math.max(img.width, img.height)), c = el("canvas", { width: Math.max(1, Math.round(img.width * k)), height: Math.max(1, Math.round(img.height * k)) });
  c.getContext("2d").drawImage(img, 0, 0, c.width, c.height);
  img.close();
  return c;
}

export function stickerTools({ get, set }) {
  const s = get();
  const outline = s.of.startsWith("set:") ? null : colourChip({ label: "Outline", color: s.outline?.color ?? null,
    oninput: (c) => set((p) => { p.outline = { color: c, width: p.outline?.width ?? 0.03 }; }, false), onchange: () => set(() => {}), none: () => set((p) => { delete p.outline; }) });
  const shadow = act("Shadow", "shadow", () => { set((p) => { if (p.shadow) delete p.shadow; else p.shadow = true; }); shadow.ariaPressed = String(Boolean(get().shadow)); });
  shadow.ariaPressed = String(Boolean(s.shadow));
  return [outline && el("span", { className: "ph-degrees", text: "Outline", style: "margin: 0 -2px 0 8px" }), outline, shadow].filter(Boolean);
}

// what every piece has: how clear it is, mirrored, one more of it, which lies
// over which, held where it is, taken away
export function pieceTools({ get, set, copy, order, remove }) {
  const clear = el("c-slider", { label: "Opacity", bare: true, min: 10, max: 100, value: Math.round((get().opacity ?? 1) * 100), format: (v) => `${v} %`, className: "pc-clear", title: "Opacity",
    oninput: (e) => set((p) => { p.opacity = e.detail / 100; }, false), onchange: () => set(() => {}) });
  return [clear, ...orderTools({ get, set, copy, order }), act("Remove", "trash", remove, "Delete")];
}
// the same without the two that Markup has among its own. `keys`: whether they
// are pressed by key there
export function orderTools({ get, set, copy, order, mirror = true, keys = true }) {
  const lock = act("Lock", "padlock", () => { set((p) => { if (p.locked) delete p.locked; else p.locked = true; }); lock.ariaPressed = String(Boolean(get().locked)); });
  lock.ariaPressed = String(Boolean(get().locked));
  return [mirror && act("Mirror", "flip", () => set((p) => { p.mirror = !p.mirror; })), act("Forward", "to-front", () => order(1), keys ? "]" : undefined), act("Backward", "to-back", () => order(-1), keys ? "[" : undefined), act("Duplicate", "copy", copy, keys ? "Ctrl+D" : undefined), lock].filter(Boolean);
}

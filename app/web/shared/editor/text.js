// The editor for a text kept as Markdown, in any element of any app: the lines, the
// "/" menu and the bar are the ones Pages has (editor.js). It keeps nothing: the
// Markdown goes in and comes out, files go through whoever uses it, and a lock
// empties it. docs/design/app.md, The editor
"use strict";

import { el, icon } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import { drawn as emojiEl, ownEmoji, picture as ownPicture } from "../emoji/own.js";
import { editor, plain } from "./editor.js";
import { lines, markdownOf, wordsOf } from "./lines.js";
import { cut, runsOf, tidy } from "./marks.js";
import { cells } from "./table.js";

// what Markdown has a way to say
const KINDS = ["text", "h1", "h2", "h3", "todo", "bullet", "number", "quote", "code", "divider", "table", "today", "emoji"];
const LISTS = ["bullet", "number", "todo"];
const MARKS = ["bold", "italic", "strike", "code", "link"];
const STEP = 800; // ms of typing on that one undo takes back
const MOST_STEPS = 200;

// every one there is, for the lock and for where the cursor went
const all = new Set();
const each = (fn) => { for (const w of all) { const t = w.deref(); if (t) fn(t); else all.delete(w); } };
window.addEventListener("commonty-locked", () => { each((t) => t.me.empty()); all.clear(); });
const look = () => setTimeout(() => { if (document.hasFocus()) each((t) => t.look(document.activeElement)); });
document.addEventListener("focusout", look);
document.addEventListener("pointerdown", look);

// Markdown has lines inside lines in lists only: whether one had to move out
function level(blocks) {
  let last = -1, moved = false;
  for (const b of blocks) {
    const most = LISTS.includes(b.type) ? last + 1 : 0, to = Math.min(b.depth ?? 0, most);
    if ((b.depth ?? 0) !== to) { b.depth = to || undefined; moved = true; }
    last = LISTS.includes(b.type) ? to : -1;
  }
  return moved;
}

const fresh = () => `md-new-${crypto.randomUUID()}`;
const cell = (text = "") => ({ id: fresh(), type: "cell", text });

// a table's own edits, made here (in Pages the app makes them)
function shape(blocks, e) {
  const b = blocks.find((x) => x.id === e.block), t = b?.table;
  const make = (rows, cols) => ({ header: true, side: false, cols: Array.from({ length: cols }, fresh), rows: Array.from({ length: rows }, () => ({ id: fresh(), cells: Array.from({ length: cols }, () => cell()) })) });
  const set = (c, text) => { c.text = text; c.spans = undefined; };
  const to = (list, of, by, before) => { const [x] = list.splice(of, 1); list.splice(by - (of < by ? 1 : 0) + (before ? 0 : 1), 0, x); };
  const at = t && { r: t.rows.findIndex((r) => r.id === e.of), c: t.cols.indexOf(e.of), br: t.rows.findIndex((r) => r.id === e.by), bc: t.cols.indexOf(e.by) };
  const align = t && (t.align ??= t.cols.map(() => "-"));
  switch (e.do) {
    case "copy_blocks": {
      const from = e.blocks.map((id) => blocks.find((x) => x.id === id));
      blocks.splice(blocks.findIndex((x) => x.id === e.after) + 1, 0, ...from.map(({ was, ...x }, i) => ({ ...structuredClone(x), id: e.new[i], ...(x.table ? { table: { ...structuredClone(x.table), rows: x.table.rows.map((r) => ({ id: fresh(), cells: r.cells.map((c) => ({ ...structuredClone(c), id: fresh() })) })) } } : {}) })));
      break;
    }
    case "add_table":
      b.type = "table";
      b.text = "";
      b.spans = undefined;
      b.table = make(e.words?.length ?? e.rows, e.words ? Math.max(...e.words.map((r) => r.length)) : e.cols);
      e.words?.forEach((r, i) => r.forEach((w, c) => set(b.table.rows[i].cells[c], w)));
      break;
    case "fill": {
      const r0 = t.rows.findIndex((r) => r.cells.some((c) => c.id === e.of)), c0 = t.rows[r0].cells.findIndex((c) => c.id === e.of);
      while (t.cols.length < c0 + Math.max(...e.words.map((r) => r.length))) { t.cols.push(fresh()); align.push("-"); for (const r of t.rows) r.cells.push(cell()); }
      while (t.rows.length < r0 + e.words.length) t.rows.push({ id: fresh(), cells: t.cols.map(() => cell()) });
      e.words.forEach((r, i) => r.forEach((w, c) => set(t.rows[r0 + i].cells[c0 + c], w)));
      break;
    }
    case "add_row": t.rows.splice(at.r < 0 ? t.rows.length : at.r + (e.before ? 0 : 1), 0, { id: fresh(), cells: t.cols.map(() => cell()) }); break;
    case "add_col": {
      const c = at.c < 0 ? t.cols.length : at.c + (e.before ? 0 : 1);
      t.cols.splice(c, 0, fresh());
      align.splice(c, 0, "-");
      for (const r of t.rows) r.cells.splice(c, 0, cell());
      break;
    }
    case "delete_row": t.rows.splice(at.r, 1); break;
    case "delete_col": t.cols.splice(at.c, 1); align.splice(at.c, 1); for (const r of t.rows) r.cells.splice(at.c, 1); break;
    case "move_row": to(t.rows, at.r, at.br, e.before); break;
    case "move_col": for (const list of [t.cols, align, ...t.rows.map((r) => r.cells)]) to(list, at.c, at.bc, e.before); break;
  }
  return b;
}

// A text to write in. Gives { el, value, focus(where), empty() }: `el` is put anywhere,
// `value` is the Markdown, read or set at any time.
//   value, label, hint     the Markdown it begins with, its name, what an empty one says
//   small                  the form for a comment: a field that grows with its text
//   onchange(markdown)     something in it was changed
//   onleave(markdown)      the person went on to something else
//   open(url), fail(why)   a link was pressed; something could not be done
//   attach(only, files)    a file is to go in: from the "/" menu (`only`: "image", "video",
//                          "audio", "pdf" or nothing) or `files` pasted. Gives (a promise of)
//                          [{ name, url, image }]; without it no command for files is there
//   takes                  those of the above that can go in, where not all can
//   image(url)             (a promise of) the address a picture is shown from, or null.
//                          With both, the person's own emoji are offered: one that is used goes
//                          in as a small picture named `:its_name:`, for whoever reads the text
//   offers(text, at), choose(hit, put)  what "@" offers, as editor.js has it; put(words, link),
//                          without a link for words alone
//   kinds                  the kinds of line it offers, fewer than all
// A key it has no use for goes on to the element around it: Ctrl+Enter, Esc when
// nothing of its own is open, Tab outside a list
export function textEditor({ value = "", label = "Text", hint, small = false, onchange, onleave, open, fail, attach, takes = null, image, offers, choose, kinds = KINDS }) {
  let page = { blocks: [] }, before = "", said = value, inside = false;
  let undo = [], redo = [], last = null, apart = true, when = 0, telling = false;

  const copy = () => ({ blocks: structuredClone(page.blocks), before, at: ed.cursor() });
  const md = () => markdownOf(page.blocks, before);
  function tell() {
    if (telling) return;
    telling = true;
    queueMicrotask(() => {
      telling = false;
      if (level(page.blocks)) { const at = ed.cursor(); ed.redraw(page, at?.block ?? null, at ?? 0); }
      last = copy();
      const now = md();
      root.classList.toggle("bare", bare());
      if (now === said) return;
      said = now;
      onchange?.(now);
    });
  }
  // what was before the first edit of a step is what undo gives back
  function step(kind) {
    const now = Date.now();
    if (last && (apart || kind !== "set_text" || now - when > STEP)) { if (!telling || apart) undo.push(last); if (undo.length > MOST_STEPS) undo.shift(); }
    redo = [];
    apart = false;
    when = now;
  }
  function back(from, onto) {
    const to = from.pop();
    if (!to) return;
    onto.push(copy());
    page = { blocks: structuredClone(to.blocks) };
    before = to.before;
    apart = true;
    const at = to.at && page.blocks.some((b) => b.id === to.at.block || cells(b).some((c) => c.id === to.at.block)) ? to.at : null;
    ed.closeMenu();
    ed.redraw(page, at?.block ?? page.blocks.at(-1).id, at ?? "end");
    tell();
  }
  const bare = () => page.blocks.length === 1 && page.blocks[0].type === "text" && !page.blocks[0].text;
  // where files, or lines that were pasted, go: in the place of an empty line, else under it
  function putIn(b, made) {
    step("put");
    const i = page.blocks.findIndex((x) => x.id === b?.id), on = page.blocks[i], bare_ = on?.type === "text" && !on.text;
    page.blocks.splice(i < 0 ? page.blocks.length : bare_ ? i : i + 1, bare_ ? 1 : 0, ...made);
    const end = made.at(-1);
    if (end.type === "image" || end.type === "divider") page.blocks.splice(page.blocks.indexOf(end) + 1, 0, { id: fresh(), type: "text", text: "" });
    ed.redraw(page, end.type === "image" || end.type === "divider" ? page.blocks[page.blocks.indexOf(end) + 1].id : end.id, "end");
    tell();
  }
  function remove(b) {
    step("remove");
    const i = page.blocks.indexOf(b);
    page.blocks.splice(i, 1);
    if (!page.blocks.length) page.blocks.push({ id: fresh(), type: "text", text: "" });
    ed.redraw(page, (page.blocks[i] ?? page.blocks.at(-1)).id, 0);
    tell();
  }
  async function files(b, only, given) {
    try {
      const got = await attach(only, given);
      if (!root.isConnected || !got?.length) return;
      putIn(b, got.map((f) => (f.image ? { id: fresh(), type: "image", alt: f.name.replace(/[[\]\n]/g, " "), url: f.url } : { id: fresh(), type: "text", text: f.name, spans: [{ text: f.name, marks: [], link: f.url }] })));
    } catch (e) { fail(e); }
  }

  // a copy of the picture goes with the text, once; those who read it have no list of this person's
  const taken = new Map();
  async function own(id) {
    const { name } = (await ownEmoji()).find((e) => e.id === id) ?? {}, had = taken.get(id);
    if (had && md().includes(`](${had})`)) return { name, file: had };
    const src = name && await ownPicture(id);
    if (!src) throw new Error("This emoji cannot be read now");
    const bytes = Uint8Array.from(atob(src.slice(src.indexOf(",") + 1)), (c) => c.charCodeAt(0));
    const [got] = await attach("image", [new File([bytes], `${name}.png`, { type: "image/png" })]);
    if (!got) throw new Error("This emoji could not be put in");
    taken.set(id, got.url);
    return { name, file: got.url };
  }

  const ed = editor({
    label, hint: hint ?? "Type / for commands", marks: MARKS, fail,
    kinds: (k) => kinds.includes(k.type) || (k.type === "attach" && Boolean(attach) && (!takes || takes.includes(k.only))),
    // (only lists stand inside each other in Markdown)
    nests: (b, over) => LISTS.includes(b.type) && LISTS.includes(over.type),
    sides: false,
    addresses: true,
    send(e) { step(e.do); if (e.do === "set_type") { const b = page.blocks.find((x) => x.id === e.block); if (b) { b.asis = b.level = undefined; if (!LISTS.includes(b.type)) b.depth = undefined; } } tell(); },
    shaped(e, to) {
      const all = [e].flat();
      step(all[0].do);
      let b;
      for (const one of all) b = shape(page.blocks, one);
      const at = to(b.table);
      ed.redraw(page, at?.id ?? null, 0);
      tell();
    },
    cut() { if (telling) last = copy(); apart = true; },
    open: (url) => open?.(url),
    shortcuts: () => true,
    recent: () => [], used: () => {},
    picture: (url) => image?.(url) ?? null,
    useOwn: attach && image && (!takes || takes.includes("image")) && own,
    offers, choose: choose && ((hit, b) => choose(hit, (words, link) => ed.putLink(b, hit.from, hit.to, words, link ?? ""))),
    row(b) {
      if (b.type !== "image") return null;
      const holder = el("span", { className: "epic" }, el("span", { className: "ealt" }, icon("photos", 16), b.alt || "Picture"));
      picture(b.url, b.alt, image).then((i) => { if (i) holder.replaceChildren(i); });
      return el("div", { className: "blk imagecard", dataset: { id: b.id }, tabIndex: 0, onkeydown: (e) => { if (e.key === "Backspace" || e.key === "Delete") { e.preventDefault(); remove(b); } } }, holder,
        el("c-iconbutton", { icon: "x", size: "small", label: "Remove", onclick: () => remove(b) }));
    },
    pick(k, b) {
      if (k.type !== "attach") return false;
      ed.sendText(b, "");
      ed.redraw(page, b.id, 0);
      files(b, k.only);
      return true;
    },
    pasted(e, into, at) {
      const given = [...(e.clipboardData?.files ?? [])], text = (e.clipboardData?.getData("text/plain") ?? "").replace(/\r\n?/g, "\n");
      if (given.length && !text) { if (attach) files(into, undefined, given); return Boolean(attach); }
      // Markdown is what it says here too; a table of cells the editor knows itself
      if (!into || into.type === "code" || !text.trim() || /<table\b/i.test(e.clipboardData.getData("text/html"))) return false;
      const made = into.type === "cell" ? [] : lines(text).blocks.map(({ was, ...b }) => ({ ...b, id: fresh() }));
      if (made.length === 1 ? made[0].type !== "text" && !into.text : made.length > 1 && at.start === at.end && !(into.text ?? "").slice(at.end)) { putIn(into, made); return true; }
      const words = tidy(wordsOf(text));
      if (!words) return false;
      const runs = runsOf(into), end = at.start + words.reduce((n, r) => n + r.text.length, 0), row = ed.rowOf(into.id);
      apart = true;
      const spans = tidy([...cut(runs, 0, at.start), ...words, ...cut(runs, at.end, plain(row).length)]);
      ed.sendText(into, spans.map((r) => r.text).join(""), spans);
      ed.redraw(page, into.id, { start: end, end });
      apart = true;
      return true;
    },
  });
  // (Shift+Enter and the rest go as in Pages; undo is this text's own, the browser's does not know the lines)
  ed.body.addEventListener("keydown", (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey || ed.composing()) return;
    const k = e.key.toLowerCase(), again = k === "y" || (k === "z" && e.shiftKey);
    if (!again && k !== "z") return;
    e.preventDefault();
    e.stopPropagation();
    if (again) back(redo, undo); else back(undo, redo);
  });
  const root = el("div", { className: `editor etext${small ? " small" : ""}`, onmousedown: (e) => { if (e.target === root || e.target === ed.holder) { e.preventDefault(); ed.atEnd(); } } }, ed.holder, small ? null : ed.tail);

  // (a key that did something here is none for what is around the text)
  root.addEventListener("keydown", (e) => { if (e.defaultPrevented) e.stopPropagation(); });
  // left: the cursor is outside, and in nothing this text has opened
  root.addEventListener("focusin", () => { inside = true; });
  const where = (to) => {
    if (!inside || !root.isConnected || root.contains(to) || to?.closest(".c-layer") || (to === document.body && document.querySelector(".c-layer"))) return;
    inside = false;
    ed.closeMenu();
    apart = true;
    onleave?.(md());
  };

  ed.tail.tabIndex = -1; // (the keyboard has Enter)
  function set(text) {
    said = text;
    const read = lines(text);
    page = { blocks: read.blocks.length ? read.blocks : [{ id: fresh(), type: "text", text: "" }] };
    before = read.before;
    undo = [];
    redo = [];
    apart = true;
    ed.closeMenu();
    ed.redraw(page);
    last = copy();
    root.classList.toggle("bare", bare());
  }
  set(value);
  const me = {
    el: root,
    get value() { return md(); },
    set value(text) { if (text !== md()) set(text); },
    // "start", or behind the last word
    focus(where = "end") { const b = page.blocks[where === "start" ? 0 : page.blocks.length - 1]; ed.focusAt(b.id, where === "start" ? 0 : "end"); },
    empty() { inside = false; set(""); },
  };
  all.add(new WeakRef(root.text = { me, look: where }));
  return me;
}

async function picture(url, alt, image) {
  const src = image ? await Promise.resolve(image(url)).catch(() => null) : null; // its name stands there
  return src ? el("img", { src, alt, loading: "lazy", decoding: "async" }) : null;
}

// ---- the text as it reads ----

const TASK = /^(?:[ \t]|> ?|(?:[-*+]|\d{1,9}[.)])[ \t]+)*(?:[-*+]|\d{1,9}[.)])[ \t]+\[(?=[ xX]\][ \t])/;
// where each checklist mark stands in `text`, in order; none inside code
export function tasks(text) {
  const out = [];
  let at = 0, fence = "";
  for (const line of text.split("\n")) {
    const f = /^\s*(`{3,}|~{3,})/.exec(line)?.[1];
    if (fence) { if (f?.startsWith(fence) && !line.trim().slice(f.length)) fence = ""; } else if (f) fence = f;
    else { const m = TASK.exec(line); if (m) out.push(at + m[0].length); }
    at += line.length + 1;
  }
  return out;
}
// `text` with its checklist's mark `n` the other way round
export function ticked(text, n) {
  const at = tasks(text)[n];
  return at === undefined ? text : text.slice(0, at) + (text[at] === " " ? "x" : " ") + text.slice(at + 1);
}

// The Markdown as it reads. open(url): a link pressed; tick(markdown): a checklist
// mark pressed, with the text as it is then, all else in it untouched; image(url) as above
export function textView(text, { open, tick, image } = {}) {
  const web = (url) => (/^https?:\/\//i.test(url.trim()) ? url.trim() : null);
  const drawn = (url, alt) => {
    if (/^:[^:\s]+:$/.test(alt)) {
      const at = el("span", { text: alt });
      Promise.resolve(image(url)).then((src) => { if (src) at.replaceWith(emojiEl(alt.slice(1, -1), src)); }, () => {}); // its name stands there
      return el("span", {}, at);
    }
    const holder = el("span", { className: "epic" }, el("span", { className: "ealt" }, icon("photos", 16), alt || "Picture"));
    picture(url, alt, image).then((i) => { if (i) holder.replaceChildren(i); });
    return holder;
  };
  const box = el("div", { className: "eview md", onclick: (e) => {
    const a = e.target.closest("a[href]");
    if (a) { e.preventDefault(); open?.(a.getAttribute("href")); }
  } }, markdown(text, { typed: true, link: web, ...(image ? { image: drawn } : {}) }));
  for (const a of box.querySelectorAll("a[href]")) a.title = a.getAttribute("href");
  const marks = [...box.querySelectorAll("li.task > input")], at = tasks(text);
  // only where the page and the text agree on every mark is one pressed
  if (tick && at.length === marks.length && marks.every((x, n) => x.checked === (text[at[n]] !== " "))) {
    marks.forEach((x, n) => { x.disabled = false; x.onchange = () => tick(ticked(text, n)); });
  }
  return box;
}

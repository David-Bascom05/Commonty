// A terminal on the page. Only the rows in view are on it, their text put
// there as text:
//   const t = new Terminal({ label, send, resized, titled });
//   place.append(t.el); t.focus();
//   await t.write(bytes);
//   t.close();
// send(bytes): what the person typed, for the machine; resized(cols, rows);
// titled(name): what the machine calls the window, plain text to show with
// care, as the machine is not trusted. Without `send` it is for reading: no
// keys, no cursor and no answers, and text() is all it holds.
// write() is done when the bytes are read: who waits for it before the next
// ones never holds more than it was given, and the page goes on meanwhile
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { adopt } from "../../kit/style.js";
import { menu } from "../../kit/menu.js";
import { toast } from "../../kit/toast.js";
import { INK, PAPER, Reader } from "./reader.js";
import { pieces, style, textIn, whole, wordAt } from "./look.js";
import { keyed, moused, pasted } from "./keys.js";

const hex = (n) => `#${n.toString(16).padStart(6, "0")}`;

adopt("terminal", `
.c-term { position: relative; min-width: 0; min-height: 0; height: 100%; background: ${hex(PAPER)}; color: ${hex(INK)}; border-radius: var(--r-sm); overflow: hidden;
  font: 500 var(--t-sm) var(--mono); font-variant-ligatures: none; font-kerning: none; letter-spacing: 0; direction: ltr; }
.c-term:focus-within { outline: 2px solid var(--focus); outline-offset: 1px; }
.c-term .view { position: absolute; inset: 8px 0 8px 10px; overflow-x: hidden; overflow-y: scroll; overflow-anchor: none; cursor: text; user-select: none; -webkit-user-select: none; scrollbar-color: #5b635e transparent; }
.c-term .tall { position: relative; overflow: hidden; }
.c-term .line { position: absolute; left: 0; right: 0; height: var(--row); line-height: var(--row); white-space: pre; overflow: hidden; contain: strict; }
.c-term .line span { display: inline-block; height: var(--row); vertical-align: top; overflow: hidden; unicode-bidi: bidi-override; }
.c-term .cursor { position: absolute; z-index: 1; height: var(--row); line-height: var(--row); white-space: pre; overflow: hidden; pointer-events: none; box-shadow: inset 0 0 0 1px ${hex(INK)}; color: transparent; }
.c-term:focus-within .cursor { background: ${hex(INK)}; color: ${hex(PAPER)}; }
.c-term:focus-within .cursor.under { background: none; color: transparent; box-shadow: inset 0 -2px ${hex(INK)}; }
.c-term:focus-within .cursor.bar { background: none; color: transparent; box-shadow: inset 2px 0 ${hex(INK)}; }
.c-term.reads .cursor { visibility: hidden; }
.c-term textarea { position: absolute; width: 1px; height: var(--row); padding: 0; border: 0; margin: 0; outline: 0; resize: none; opacity: 0; overflow: hidden; white-space: pre; font: inherit; }
.c-term .size { position: absolute; visibility: hidden; white-space: pre; }
`);

// read at a time, and for how long before the page has its turn (ms)
const PIECE = 2048, TURN = 8;
// a program may ask that a half-drawn screen is not shown, for this long (ms)
const HELD = 150;
// rows kept ready above and below those in view
const NEAR = 3;
const MAC = /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "");
const PICKED = { background: "#2f5a8a", color: "#ffffff" };

export class Terminal {
  constructor({ label = "Terminal", send = null, resized = null, titled = null, cols = 80, rows = 24 }) {
    this.reader = new Reader(cols, rows);
    this.reads = !send;
    this.send = (what) => send?.(typeof what === "string" ? new TextEncoder().encode(what) : what);
    this.resized = resized;
    this.titled = titled;
    this.queue = [];
    this.until = 0;
    this.timer = this.frame = this.edge = null;
    this.closed = false;
    this.follow = true; // at the newest line, and staying there
    this.gone = 0;
    this.title = "";
    this.drawn = new Map(); // a line's number -> its row
    this.cell = 8;
    this.row = 18;
    this.pick = null; // { from, to }, each { n, x }: what the person marked
    this.wheel = 0;

    this.input = el("textarea", { ariaLabel: label, autocapitalize: "off", autocomplete: "off", autocorrect: false, spellcheck: false, rows: 1, readOnly: this.reads }); // unseen: where the keys and other scripts' letters come in
    this.mark = el("div", { className: "cursor", ariaHidden: "true" });
    this.tall = el("div", { className: "tall" }, this.mark, this.input);
    this.view = el("div", { className: "view" }, this.tall);
    this.size = el("span", { className: "size", ariaHidden: "true", text: "0".repeat(100) });
    this.el = el("div", { className: `c-term${this.reads ? " reads" : ""}` }, this.size, this.view);

    this.input.addEventListener("keydown", (e) => this.key(e));
    this.input.addEventListener("input", (e) => { if (!e.isComposing) this.typed(); });
    this.input.addEventListener("compositionend", () => this.typed());
    this.input.addEventListener("paste", (e) => { e.preventDefault(); this.paste(e.clipboardData.getData("text/plain")); });
    this.input.addEventListener("copy", (e) => { if (this.pick) { e.preventDefault(); e.clipboardData.setData("text/plain", this.picked()); } });
    for (const [name, said] of [["focus", "\x1b[I"], ["blur", "\x1b[O"]]) this.input.addEventListener(name, () => { if (this.reader.mode.focus) this.send(said); });
    this.view.addEventListener("scroll", () => { this.follow = this.view.scrollTop + this.view.clientHeight >= this.tall.offsetHeight - this.row / 2; this.soon(); });
    this.view.addEventListener("pointerdown", (e) => this.down(e));
    this.view.addEventListener("pointermove", (e) => this.move(e));
    for (const name of ["pointerup", "pointercancel"]) this.view.addEventListener(name, (e) => this.up(e));
    this.view.addEventListener("wheel", (e) => this.wheeled(e), { passive: false });
    this.view.addEventListener("contextmenu", (e) => this.asked(e));
    this.watch = watchSizes(() => this.fit());
    this.watch.observe(this.el);
    // a letter's size changes too, as when the font has come
    this.watch.observe(this.size);
  }

  focus() { this.input.focus({ preventScroll: true }); }

  close() {
    this.closed = true;
    this.watch.disconnect();
    clearTimeout(this.timer);
    clearInterval(this.edge);
    cancelAnimationFrame(this.frame);
    for (const q of this.queue.splice(0)) q.done();
  }

  // ---- what the machine prints ----

  write(bytes) {
    if (this.closed) return Promise.resolve();
    return new Promise((done) => {
      this.queue.push({ bytes, at: 0, done });
      // at once while the page's next turn is not due
      if (this.timer === null) this.until = performance.now() + TURN;
      if (performance.now() < this.until) this.read();
    });
  }

  read() {
    while (this.queue.length) {
      const q = this.queue[0];
      this.reader.write(q.bytes.subarray(q.at, q.at + PIECE));
      q.at += PIECE;
      if (q.at >= q.bytes.length) { this.queue.shift(); q.done(); }
      if (performance.now() >= this.until) break;
    }
    const said = this.reader.take();
    if (said) this.send(said);
    // the page's turn comes even when all is read: many small writes are a
    // flood too
    this.timer ??= setTimeout(() => {
      this.timer = null;
      this.until = performance.now() + TURN;
      if (this.queue.length) this.read();
    }, 0);
    this.soon();
  }

  // ---- drawing ----

  soon() { if (!this.frame && !this.closed) this.frame = requestAnimationFrame(() => { this.frame = null; this.draw(); }); }

  // the first line there is to see: a full screen program's has no past
  get base() { return this.reader.other ? this.reader.past.length : 0; }

  fit() {
    const wide = this.size.getBoundingClientRect().width / 100;
    const { clientWidth, clientHeight } = this.view;
    if (this.closed || !wide || !clientWidth || !clientHeight) return; // not to be seen now
    this.cell = wide;
    this.row = Math.round(this.size.getBoundingClientRect().height) || this.row;
    this.el.style.setProperty("--row", `${this.row}px`);
    const { cols, rows } = this.reader;
    this.reader.resize(Math.floor(clientWidth / this.cell), Math.floor(clientHeight / this.row));
    if (cols !== this.reader.cols || rows !== this.reader.rows) {
      this.pick = null;
      this.resized?.(this.reader.cols, this.reader.rows);
    }
    for (const r of this.drawn.values()) { r.is = null; r.top = -1; }
    // in this frame: a later one shows the old lines past the new edge first
    cancelAnimationFrame(this.frame);
    this.frame = null;
    this.draw();
  }

  draw() {
    const r = this.reader, now = performance.now();
    if (r.mode.held) {
      this.held ??= now;
      if (now - this.held < HELD) { this.soon(); return; }
    } else this.held = null;
    if (r.title !== this.title) { this.title = r.title; this.titled?.(r.title); }
    if (this.pick && (this.pick.other !== Boolean(r.other) || this.pick.to.n < r.gone)) this.pick = null;

    const { base } = this, count = r.length - base;
    // the screen's own rows can always be brought whole to the view's top
    const tall = Math.max(count * this.row, (count - r.rows) * this.row + this.view.clientHeight);
    if (tall !== this.was) { this.was = tall; this.tall.style.height = `${tall}px`; }
    // what the person reads stays where it is while older lines go
    if (this.follow) this.view.scrollTop = tall;
    else if (r.gone !== this.gone) this.view.scrollTop -= (r.gone - this.gone) * this.row;
    this.gone = r.gone;

    const top = Math.floor(this.view.scrollTop / this.row);
    const first = Math.max(0, top - NEAR), last = Math.min(count, top + Math.ceil(this.view.clientHeight / this.row) + 1 + NEAR);
    const wanted = r.gone + base, free = [];
    for (const [n, row] of this.drawn) if (n < wanted + first || n >= wanted + last) { free.push(row); this.drawn.delete(n); }
    for (let i = first; i < last; i++) {
      const n = wanted + i, line = r.line(base + i);
      let row = this.drawn.get(n);
      if (!row) {
        row = free.pop() ?? { el: el("div", { className: "line" }), is: null, top: -1 };
        if (!row.el.isConnected) this.tall.append(row.el);
        this.drawn.set(n, row);
      }
      if (row.top !== i) { row.top = i; row.el.style.top = `${i * this.row}px`; }
      const [from, to] = this.pickedOn(n, line), is = `${line.rev} ${from} ${to}`;
      if (row.is !== is) { row.is = is; row.el.replaceChildren(...pieces(line, r.cols, from, to).map((p) => this.piece(p))); }
    }
    for (const row of free) row.el.remove();
    this.cursor(count);
  }

  piece(p) {
    const e = el("span", { text: p.text }), look = style(p.ink, p.paper), s = e.style;
    s.width = `${p.cells * this.cell}px`;
    s.color = p.picked ? PICKED.color : look.color;
    if (p.picked || look.background) s.background = p.picked ? PICKED.background : look.background;
    if (look.bold) s.fontWeight = "600";
    if (look.italic) s.fontStyle = "italic";
    if (look.underline || look.strike) s.textDecoration = [look.underline && "underline", look.strike && "line-through"].filter(Boolean).join(" ");
    return e;
  }

  cursor(count) {
    const r = this.reader, { x, y } = r.cur, line = r.lines[y];
    const top = `${(count - r.rows + y) * this.row}px`, left = `${x * this.cell}px`;
    const [from, to] = whole(line, r.cols, x, x + 1);
    this.mark.hidden = !r.mode.cursor;
    this.mark.className = `cursor${r.shape === 3 || r.shape === 4 ? " under" : r.shape >= 5 ? " bar" : ""}`;
    this.mark.textContent = textIn(line, from, to);
    Object.assign(this.mark.style, { top, left: `${from * this.cell}px`, width: `${(to - from) * this.cell}px`, display: r.mode.cursor ? "" : "none" });
    // where other scripts' own windows open
    Object.assign(this.input.style, { top, left });
  }

  // ---- keys and pasting ----

  say(text) {
    if (!text || this.reads) return;
    this.follow = true;
    this.pick = null;
    this.send(text);
    this.soon();
  }

  typed() {
    const text = this.input.value;
    this.input.value = "";
    this.say(text.replace(/\n/g, "\r"));
  }

  key(e) {
    const mine = () => { e.preventDefault(); e.stopPropagation(); };
    const letter = e.key.toLowerCase();
    if (letter === "c" && (MAC ? e.metaKey : e.ctrlKey && e.shiftKey)) { mine(); this.copy(); return; }
    // the page's own paste, which comes as an event
    if (letter === "v" && (MAC ? e.metaKey : e.ctrlKey && e.shiftKey)) { e.stopPropagation(); return; }
    if (e.key === "Insert" && e.shiftKey) return;
    if (e.shiftKey && !e.ctrlKey && !e.altKey && !this.reader.other && (e.key === "PageUp" || e.key === "PageDown")) {
      mine();
      this.view.scrollTop += (e.key === "PageUp" ? -1 : 1) * (this.reader.rows - 1) * this.row;
      return;
    }
    if (this.reads) { if (this.moved(e, letter)) mine(); return; }
    const said = keyed(e, this.reader.mode, MAC);
    if (said === null) return;
    mine();
    this.say(said);
  }

  // one for reading has the page's own keys: none is a program's
  moved(e, letter) {
    if (MAC ? e.metaKey : e.ctrlKey) {
      if (letter === "c") this.copy(); else if (letter === "a") this.all(); else return false;
      return true;
    }
    const page = this.reader.rows - 1, by = { ArrowUp: -1, ArrowDown: 1, PageUp: -page, PageDown: page, Home: -Infinity, End: Infinity }[e.key];
    if (!by) return false;
    this.view.scrollTop = Math.min(this.tall.offsetHeight, Math.max(0, this.view.scrollTop + by * this.row));
    return true;
  }

  paste(text) { this.say(text && pasted(text, this.reader.mode)); }

  // ---- marking and copying ----

  // the place under the pointer: a line's number, and `x` in cells
  at(e) {
    const box = this.tall.getBoundingClientRect(), r = this.reader, { base } = this;
    const i = Math.min(r.length - base - 1, Math.max(0, Math.floor((e.clientY - box.top) / this.row)));
    return { n: r.gone + base + i, x: Math.min(r.cols, Math.max(0, (e.clientX - box.left) / this.cell)), y: i - (r.length - base - r.rows) };
  }

  line(n) { return this.reader.line(n - this.reader.gone); }

  pickedOn(n, line, p = this.pick) {
    const { cols } = this.reader;
    if (!p || n < p.from.n || n > p.to.n) return [0, 0];
    const [from, to] = [n === p.from.n ? p.from.x : 0, n === p.to.n ? p.to.x : cols];
    return from < to ? whole(line, cols, from, to) : [0, 0];
  }

  // the marked text: one line where the terminal only wrapped it
  picked(pick = this.pick) {
    const { reader } = this;
    if (!pick) return "";
    let out = "";
    for (let n = Math.max(pick.from.n, reader.gone); n <= pick.to.n && n < reader.gone + reader.length; n++) {
      const line = this.line(n), text = textIn(line, ...this.pickedOn(n, line, pick));
      if (n === pick.to.n) out += pick.to.x >= reader.cols ? text.trimEnd() : text;
      else out += line.wrapped ? text : `${text.trimEnd()}\n`;
    }
    return out;
  }

  async copy() {
    const text = this.picked();
    if (!text) return;
    try { await navigator.clipboard.writeText(text); } catch { toast("Could not copy", { tone: "error" }); }
  }

  // all there is, without the empty rows under it
  get whole() {
    const r = this.reader, { base } = this;
    let last = r.length - 1;
    while (last > base && !textIn(r.line(last), 0, r.cols).trim()) last -= 1;
    return { from: { n: r.gone + base, x: 0 }, to: { n: r.gone + last, x: r.cols }, other: Boolean(r.other) };
  }

  text() { return this.picked(this.whole).trimEnd(); }

  all() { this.pick = this.whole; this.soon(); }

  asked(e) {
    e.preventDefault();
    menu(this.input, [
      { label: "Copy", disabled: !this.picked(), hint: MAC ? "⌘C" : "Ctrl+Shift+C", onpick: () => this.copy() },
      this.reads ? null : { label: "Paste", hint: MAC ? "⌘V" : "Ctrl+Shift+V", onpick: async () => {
        try { this.paste(await navigator.clipboard.readText()); } catch { toast(`Press ${MAC ? "⌘V" : "Ctrl+Shift+V"} to paste`); }
        this.focus();
      } },
      "-",
      { label: "Select all", onpick: () => { this.all(); this.focus(); } },
    ].filter(Boolean), { label: "Terminal", at: { x: e.clientX, y: e.clientY } });
  }

  // ---- the mouse ----

  // told to a program that asked for it; Shift keeps it the person's
  told(what, button, e) {
    if (this.reads || !this.reader.mode.mouse || e.shiftKey) return false;
    const { x, y } = this.at(e);
    const cell = `${Math.floor(x)} ${y}`;
    if (y < 0 || (what === "move" && cell === this.over)) return true;
    this.over = cell;
    const said = moused(what, button, Math.min(this.reader.cols - 1, Math.floor(x)), y, e, this.reader.mode);
    if (said) this.send(said);
    return true;
  }

  down(e) {
    if (e.button === 2 || e.target === this.input) return;
    // on the bar that scrolls
    if (e.offsetX > this.view.clientWidth && e.target === this.view) return;
    e.preventDefault();
    this.focus();
    this.view.setPointerCapture(e.pointerId);
    if (this.told("down", e.button, e)) { this.holds = e.button; return; }
    // a finger scrolls
    if (e.button !== 0 || e.pointerType === "touch") return;
    const p = this.at(e), again = e.timeStamp - (this.last?.time ?? -1e9) < 400 && Math.abs(e.clientX - this.last.x) + Math.abs(e.clientY - this.last.y) < 6;
    this.last = { time: e.timeStamp, x: e.clientX, y: e.clientY, times: again ? (this.last.times % 3) + 1 : 1 };
    if (e.shiftKey && this.start) { this.mode = 1; this.reach(p); return; }
    this.mode = this.last.times;
    this.start = p;
    this.pick = null;
    if (this.mode > 1) this.reach(p);
    this.dragging = true;
    this.soon();
  }

  // marks from where the press began to `p`: by cells, words or lines
  reach(p) {
    const { cols } = this.reader, ordered = p.n < this.start.n || (p.n === this.start.n && p.x < this.start.x) ? [p, this.start] : [this.start, p];
    if (ordered[0].n < this.reader.gone) return;
    const [from, to] = ordered.map((q) => ({ n: q.n, x: Math.round(q.x) }));
    if (this.mode === 2) {
      [from.x] = wordAt(this.line(from.n), cols, Math.min(cols - 1, Math.floor(ordered[0].x)));
      [, to.x] = wordAt(this.line(to.n), cols, Math.min(cols - 1, Math.floor(ordered[1].x)));
    } else if (this.mode === 3) { from.x = 0; to.x = cols; }
    this.pick = from.n === to.n && from.x === to.x ? null : { from, to, other: Boolean(this.reader.other) };
    this.soon();
  }

  move(e) {
    if (!this.dragging) { this.told("move", this.holds ?? null, e); return; }
    this.reach(this.at(e));
    // past the edge, the text comes along
    clearInterval(this.edge);
    const box = this.view.getBoundingClientRect(), by = e.clientY < box.top ? e.clientY - box.top : e.clientY > box.bottom ? e.clientY - box.bottom : 0;
    if (by) this.edge = setInterval(() => { this.view.scrollTop += by; this.reach(this.at(e)); }, 50);
  }

  up(e) {
    clearInterval(this.edge);
    if (this.dragging) { this.dragging = false; return; }
    if (this.holds !== undefined && this.holds !== null) { this.told("up", this.holds, e); this.holds = null; }
  }

  wheeled(e) {
    const { mode, other } = this.reader, mouse = mode.mouse && !e.shiftKey;
    if (this.reads || (!mouse && !other)) return; // the page scrolls it
    e.preventDefault();
    this.wheel += e.deltaMode === 1 ? e.deltaY : e.deltaY / this.row;
    const turns = Math.trunc(this.wheel);
    this.wheel -= turns;
    for (let i = 0; i < Math.min(5, Math.abs(turns)); i++) {
      if (mouse) this.told("wheel", turns < 0 ? 0 : 1, e);
      else this.send(keyed({ key: turns < 0 ? "ArrowUp" : "ArrowDown" }, mode));
    }
  }
}

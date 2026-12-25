// A terminal's reader: the bytes a machine prints, made into a screen of
// cells (what xterm-256color says a terminal does, as far as shells and full
// screen programs use it). The machine is not trusted, so:
// - nothing here touches the page. What comes out is code points and numbers,
//   never markup, and never a control character
// - what it prints can open nothing, name no link, read or write no
//   clipboard, and move or size no window: those sequences are read past
// - the answers it may ask for are fixed words and numbers. Nothing it
//   printed is ever sent back to it, as what is sent back is typed there
// - everything it can make grow has a limit below
"use strict";

import { width } from "./width.js";

export const LIMITS = {
  cols: 1000, rows: 500,
  // lines kept above the screen, and the cells they may take together
  lines: 10_000, cells: 4_000_000,
  // marks on one character, and characters with marks above the screen
  marks: 8, marked: 100_000,
  // a sequence's numbers, each at most `number`; the text of one that names
  // the window, and the name kept of it
  params: 32, number: 65_535, text: 4096, title: 200,
  // answers waiting to be sent: past it the machine asked for too many
  answers: 1024,
};

// A cell is three numbers: its code point (0 for an empty one), its ink and
// its paper. A colour is 24 bits and, above them, how to read them
export const CELL = 3;
export const COLOUR = 0xffffff, KIND = 0x3000000, PALETTE = 0x1000000, RGB = 0x2000000;
// beside the ink
export const BOLD = 1 << 26, DIM = 1 << 27, ITALIC = 1 << 28, UNDERLINE = 1 << 29, INVERSE = 1 << 30, STRIKE = 2 ** 31;
// beside the paper; a wide character's second cell is its TAIL
export const HIDDEN = 1 << 26, WIDE = 1 << 27, TAIL = 1 << 28;

// the terminal's own ink and paper
export const INK = 0xd4d4d4, PAPER = 0x101214;

const clamp = (n, lo, hi) => Math.min(hi, Math.max(lo, n));

// One line. `rev` is a new number whenever what it shows changes, so who
// draws it knows by (line, rev); `wrapped`, that the next one goes on from it
class Line {
  constructor(cols) {
    this.cells = new Uint32Array(cols * CELL);
    this.marks = null; // column -> the marks on its character
    this.wrapped = false;
    this.rev = 0;
  }

  get cols() { return this.cells.length / CELL; }
}

// What went off the top, oldest first: a ring, so a flood moves nothing
class Past {
  constructor() { this.ring = []; this.first = 0; this.marked = 0; }

  get length() { return this.ring.length; }

  at(i) { return this.ring[(this.first + i) % this.ring.length]; }

  // keeps `line`; gives back the oldest when there are `most`
  push(line, most) {
    if (line.marks && this.marked + line.marks.size > LIMITS.marked) line.marks = null;
    this.marked += line.marks?.size ?? 0;
    if (this.ring.length < most) {
      if (this.first) this.straight();
      this.ring.push(line);
      return null;
    }
    const old = this.ring[this.first];
    this.ring[this.first] = line;
    this.first = (this.first + 1) % this.ring.length;
    this.marked -= old.marks?.size ?? 0;
    return old;
  }

  pop() {
    this.straight();
    const line = this.ring.pop();
    this.marked -= line?.marks?.size ?? 0;
    return line;
  }

  // the newest `most` kept; how many went
  keep(most) {
    const over = Math.max(0, this.ring.length - most);
    if (over) {
      this.straight();
      for (const l of this.ring.splice(0, over)) this.marked -= l.marks?.size ?? 0;
    }
    return over;
  }

  straight() {
    if (this.first) this.ring = [...this.ring.slice(this.first), ...this.ring.slice(0, this.first)];
    this.first = 0;
  }
}

// DEC's line drawing set, from "`" on
const DRAWING = [..."◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·"].map((c) => c.codePointAt(0));

// where the reader is in a sequence
const GROUND = 0, ESC = 1, ESC_MORE = 2, CSI = 3, CSI_PAST = 4, OSC = 5, PAST = 6;

const fresh = () => ({ x: 0, y: 0, ink: 0, paper: 0, sets: [false, false], set: 0, origin: false, last: false });

export class Reader {
  constructor(cols, rows) {
    this.cols = clamp(cols | 0, 2, LIMITS.cols);
    this.rows = clamp(rows | 0, 1, LIMITS.rows);
    this.past = new Past();
    // lines that left the past for good: line `n` of all ever printed is
    // `gone + n`'s, so a place above the screen can be held while it fills
    this.gone = 0;
    this.revs = 0;
    this.answers = "";
    this.bells = 0;
    this.title = "";
    this.text = new TextDecoder("utf-8", { ignoreBOM: true });
    this.reset();
  }

  // ---- what who draws it asks ----

  // line `i` of the past and then the screen
  line(i) { return i < this.past.length ? this.past.at(i) : this.lines[i - this.past.length]; }

  get length() { return this.past.length + this.rows; }

  // what is to be sent to the machine, once
  take() { const a = this.answers; this.answers = ""; return a; }

  resize(cols, rows) {
    cols = clamp(cols | 0, 2, LIMITS.cols);
    rows = clamp(rows | 0, 1, LIMITS.rows);
    if (cols === this.cols && rows === this.rows) return;
    // a line keeps what no longer fits, and shows it when it fits again
    const tabs = new Uint8Array(cols);
    for (let i = 0; i < cols; i++) tabs[i] = i < this.cols ? this.tabs[i] : +(i % 8 === 0);
    this.tabs = tabs;
    this.cols = cols;
    this.fit(this, rows, !this.other);
    if (this.other) this.fit(this.other, rows, true);
    this.rows = rows;
    this.gone += this.past.keep(this.most());
    this.top = 0;
    this.bottom = rows - 1;
  }

  // the text of a line's columns, without the empty end
  static textOf(line, from = 0, to = line.cols) {
    let out = "", empty = "";
    for (let x = from; x < Math.min(to, line.cols); x++) {
      if (line.cells[x * CELL + 2] & TAIL) continue;
      const cp = line.cells[x * CELL];
      if (!cp) { empty += " "; continue; }
      out += empty + String.fromCodePoint(cp) + (line.marks?.get(x) ?? "");
      empty = "";
    }
    return out;
  }

  // ---- the bytes ----

  // what the machine printed; a character or a sequence may be cut anywhere
  write(bytes) {
    const s = this.text.decode(bytes, { stream: true });
    const n = s.length;
    let i = 0;
    while (i < n) {
      const c = s.charCodeAt(i);
      if (this.state === GROUND) {
        if (c >= 0x20 && c < 0x7f && !this.cur.sets[this.cur.set] && !this.mode.insert) { i = this.plain(s, i); continue; }
        if (c >= 0x80 || (c >= 0x20 && c < 0x7f)) {
          const cp = s.codePointAt(i);
          this.print(cp);
          i += cp > 0xffff ? 2 : 1;
          continue;
        }
      }
      if (this.state >= OSC && c !== 0x1b && c !== 0x07 && c !== 0x18 && c !== 0x1a) { i = this.words(s, i, n); continue; }
      this.step(c);
      i += 1;
    }
  }

  // a run of plain letters, the most of any flood
  plain(s, i) {
    const cur = this.cur;
    let c = s.charCodeAt(i);
    while (c >= 0x20 && c < 0x7f) {
      if (cur.last) this.wrap();
      const line = this.lines[cur.y], cells = line.cells;
      const from = cur.x, ink = cur.ink, paper = cur.paper;
      this.split(line, from);
      let x = from, at = from * CELL;
      while (x < this.cols && c >= 0x20 && c < 0x7f) {
        cells[at] = c; cells[at + 1] = ink; cells[at + 2] = paper;
        at += CELL; x += 1; i += 1;
        c = s.charCodeAt(i); // NaN past the end, which ends both
      }
      // the second half of a wide one whose first is written over
      if (x < line.cols && cells[at + 2] & TAIL) cells[at + 2] = (cells[at + 2] & ~TAIL) >>> 0;
      if (line.marks) for (let k = from; k < x; k++) line.marks.delete(k);
      line.rev = ++this.revs;
      this.letter = s.charCodeAt(i - 1);
      cur.x = x;
      if (x === this.cols) {
        cur.x = x - 1;
        cur.last = this.mode.wrap;
        // without wrapping, the last column takes each of the rest
      }
    }
    return i;
  }

  print(cp) {
    const cur = this.cur;
    if (cur.sets[cur.set] && cp >= 0x60 && cp <= 0x7e) cp = DRAWING[cp - 0x60];
    const w = width(cp);
    if (w < 0) return;
    if (w === 0) { this.mark(cp); return; }
    this.letter = cp;
    if (cur.last) this.wrap();
    if (cur.x + w > this.cols) {
      // a wide one with one column left
      if (this.mode.wrap) { this.erase(this.lines[cur.y], cur.x, this.cols); this.wrap(); } else cur.x = this.cols - w;
    }
    const line = this.lines[cur.y];
    if (this.mode.insert) this.open(line, cur.x, w);
    this.split(line, cur.x);
    this.split(line, cur.x + w);
    const at = cur.x * CELL;
    line.cells[at] = cp; line.cells[at + 1] = cur.ink; line.cells[at + 2] = w === 2 ? cur.paper | WIDE : cur.paper;
    if (w === 2) { line.cells[at + 3] = 0; line.cells[at + 4] = cur.ink; line.cells[at + 5] = cur.paper | TAIL; }
    if (line.marks) { line.marks.delete(cur.x); line.marks.delete(cur.x + 1); }
    line.rev = ++this.revs;
    cur.x += w;
    if (cur.x >= this.cols) { cur.x = this.cols - 1; cur.last = this.mode.wrap; }
  }

  // a mark goes on the character before the cursor, if there is one
  mark(cp) {
    const cur = this.cur, line = this.lines[cur.y];
    let x = cur.last ? cur.x : cur.x - 1;
    if (x > 0 && line.cells[x * CELL + 2] & TAIL) x -= 1;
    if (x < 0 || !line.cells[x * CELL]) return;
    line.marks ??= new Map();
    const had = line.marks.get(x) ?? "";
    if ([...had].length >= LIMITS.marks) return;
    line.marks.set(x, had + String.fromCodePoint(cp));
    line.rev = ++this.revs;
  }

  wrap() {
    this.lines[this.cur.y].wrapped = true;
    this.cur.x = 0;
    this.down();
  }

  // the text of a sequence that is not numbers: kept only of one that names
  // the window, read past otherwise
  words(s, i, n) {
    const from = i;
    for (; i < n; i++) {
      const c = s.charCodeAt(i);
      if (c === 0x1b || c === 0x07 || c === 0x18 || c === 0x1a) break;
    }
    if (this.state === OSC && this.said.length < LIMITS.text) this.said += s.slice(from, Math.min(i, from + LIMITS.text - this.said.length));
    return i;
  }

  step(c) {
    if (c === 0x18 || c === 0x1a) { this.state = GROUND; return; }
    if (c === 0x1b) {
      if (this.state === OSC) this.named();
      this.state = ESC;
      this.more = "";
      return;
    }
    if (this.state >= OSC) {
      if (c === 0x07) { if (this.state === OSC) { this.named(); this.state = GROUND; } }
      return;
    }
    if (c < 0x20) { this.control(c); return; }
    if (this.state === GROUND || c === 0x7f) return;
    // nothing past ASCII is in a sequence
    if (c > 0x7f) { this.state = GROUND; return; }
    if (this.state === CSI || this.state === CSI_PAST) this.csi(c); else this.esc(c);
  }

  control(c) {
    const cur = this.cur;
    if (c === 0x07) this.bells += 1;
    else if (c === 0x08) { cur.x = Math.max(0, cur.x - 1); cur.last = false; }
    else if (c === 0x09) this.tab(1);
    else if (c >= 0x0a && c <= 0x0c) { if (this.mode.newline) cur.x = 0; this.lines[cur.y].wrapped = false; this.down(); }
    else if (c === 0x0d) { cur.x = 0; cur.last = false; }
    else if (c === 0x0e) cur.set = 1;
    else if (c === 0x0f) cur.set = 0;
  }

  esc(c) {
    const ch = String.fromCharCode(c);
    if (c < 0x30) { this.more = (this.more + ch).slice(0, 2); this.state = ESC_MORE; return; }
    this.state = GROUND;
    if (this.more) {
      if (this.more === "(" || this.more === ")") this.cur.sets[this.more === "(" ? 0 : 1] = ch === "0";
      else if (this.more === "#" && ch === "8") this.screenful();
      return;
    }
    if (ch === "[") { this.state = CSI; this.nums = []; this.num = -1; this.subs = 0; this.kind = ""; }
    else if (ch === "]") { this.state = OSC; this.said = ""; }
    // the strings of DCS, SOS, PM, APC, and tmux's own for a title
    else if ("PX^_k".includes(ch)) this.state = PAST;
    else if (ch === "7") this.save();
    else if (ch === "8") this.restore();
    else if (ch === "D") this.down();
    else if (ch === "E") { this.cur.x = 0; this.down(); }
    else if (ch === "M") this.up();
    else if (ch === "H") this.tabs[this.cur.x] = 1;
    else if (ch === "c") this.reset();
    else if (ch === "=") this.mode.keypad = true;
    else if (ch === ">") this.mode.keypad = false;
  }

  // A window's name: 0 and 2. Asked whether it is dark, 10 and 11, the
  // terminal says its own two colours, always the same. The rest (links, the
  // clipboard, setting colours, folders) is not for a machine to say
  named() {
    const m = /^[02];(.*)$/s.exec(this.said), ask = /^1([01]);\?$/.exec(this.said);
    if (ask) {
      const c = (ask[1] === "0" ? INK : PAPER).toString(16);
      this.answer(`\x1b]1${ask[1]};rgb:${c.match(/../g).map((h) => h + h).join("/")}\x1b\\`);
    }
    this.said = "";
    if (m) this.title = [...m[1]].filter((c) => width(c.codePointAt(0)) >= 0).slice(0, LIMITS.title).join("");
  }

  // numbers apart by ";" are told from their own parts, apart by ":", by the
  // bits of `subs`: 38:2::1:2:3 and 38;2;1;2;3 are read as they are meant
  csi(c) {
    if (c >= 0x30 && c <= 0x39) {
      this.num = Math.min(LIMITS.number, Math.max(0, this.num) * 10 + c - 0x30);
    } else if (c === 0x3a || c === 0x3b) {
      this.push();
      if (c === 0x3a && this.nums.length < LIMITS.params) this.subs |= 1 << this.nums.length;
    } else if (c < 0x40) {
      // "?", ">" and the like only first, " ", "$" and "!" only last
      if (c >= 0x3c && (this.nums.length || this.num >= 0 || this.kind)) this.state = CSI_PAST;
      this.kind = (this.kind + String.fromCharCode(c)).slice(0, 4);
    } else {
      const past = this.state === CSI_PAST;
      this.push();
      this.state = GROUND;
      if (!past) this.run(this.kind + String.fromCharCode(c));
    }
  }

  push() {
    if (this.nums.length < LIMITS.params) this.nums.push(this.num);
    this.num = -1;
  }

  answer(s) { if (this.answers.length + s.length <= LIMITS.answers) this.answers += s; }

  run(what) {
    const cur = this.cur, line = this.lines[cur.y];
    // a number not given, and for most a 0, is 1
    const n = Math.max(1, this.nums[0]);
    const kind = Math.max(0, this.nums[0]);
    switch (what) {
      case "A": this.to(cur.x, Math.max(cur.y >= this.top ? this.top : 0, cur.y - n)); break;
      case "B": case "e": this.to(cur.x, Math.min(cur.y <= this.bottom ? this.bottom : this.rows - 1, cur.y + n)); break;
      case "C": case "a": this.to(cur.x + n, cur.y); break;
      case "D": this.to(cur.x - n, cur.y); break;
      case "E": this.to(0, Math.min(cur.y <= this.bottom ? this.bottom : this.rows - 1, cur.y + n)); break;
      case "F": this.to(0, Math.max(cur.y >= this.top ? this.top : 0, cur.y - n)); break;
      case "G": case "`": this.to(n - 1, cur.y); break;
      case "H": case "f": this.place(Math.max(1, this.nums[1] ?? 1) - 1, n - 1); break;
      case "d": this.place(cur.x, n - 1); break;
      case "I": this.tab(n); break;
      case "Z": this.tab(-n); break;
      case "J":
        if (kind === 0) { this.erase(line, cur.x, this.cols); this.blank(cur.y + 1, this.rows); }
        else if (kind === 1) { this.blank(0, cur.y); this.erase(line, 0, cur.x + 1); }
        else if (kind === 2) this.blank(0, this.rows);
        else if (kind === 3 && !this.other) this.gone += this.past.keep(0);
        break;
      case "K":
        if (kind === 0) this.erase(line, cur.x, this.cols);
        else if (kind === 1) this.erase(line, 0, cur.x + 1);
        else if (kind === 2) this.erase(line, 0, this.cols);
        break;
      case "X": this.erase(line, cur.x, Math.min(this.cols, cur.x + n)); break;
      case "@": this.open(line, cur.x, n); cur.last = false; break;
      case "P": this.close(line, cur.x, n); cur.last = false; break;
      case "L": case "M":
        if (cur.y >= this.top && cur.y <= this.bottom) {
          this.scroll(cur.y, this.bottom, what === "L" ? -n : n);
          cur.x = 0;
          cur.last = false;
        }
        break;
      case "S": this.scroll(this.top, this.bottom, n); break;
      case "T": if (this.nums.length < 2) this.scroll(this.top, this.bottom, -n); break;
      case "b":
        // within a line, as programs use it: more would be much work for few bytes
        if (this.letter) for (let i = Math.min(n, this.cols); i > 0; i--) this.print(this.letter);
        break;
      case "g":
        if (kind === 0) this.tabs[cur.x] = 0; else if (kind === 3) this.tabs.fill(0);
        break;
      case "m": this.style(); break;
      case "r": {
        const top = n - 1, bottom = Math.min(this.rows, this.nums[1] > 0 ? this.nums[1] : this.rows) - 1;
        if (top < bottom) { this.top = top; this.bottom = bottom; this.place(0, 0); }
        break;
      }
      case "s": this.save(); break;
      case "u": this.restore(); break;
      case "h": case "l": case "?h": case "?l":
        for (const m of this.nums) this.set(what[0] === "?" ? m : -m, what.endsWith("h"));
        break;
      case "!p": this.soft(); break;
      case " q": this.shape = kind <= 6 ? kind : 0; break;
      case "c": if (kind === 0) this.answer("\x1b[?62;22c"); break;
      case ">c": if (kind === 0) this.answer("\x1b[>0;0;0c"); break;
      case "n":
        if (kind === 5) this.answer("\x1b[0n");
        else if (kind === 6) this.answer(`\x1b[${cur.y - (cur.origin ? this.top : 0) + 1};${cur.x + 1}R`);
        break;
      case "?$p": { const on = this.isSet(kind); this.answer(`\x1b[?${kind};${on === undefined ? 0 : on ? 1 : 2}$y`); break; }
      default: // not known, or not for a machine to do (the window's size and place, its title read back)
    }
  }

  isSet(m) {
    const o = this.mode;
    return { 1: o.arrows, 6: this.cur.origin, 7: o.wrap, 25: o.cursor, 1000: o.mouse === 1000, 1002: o.mouse === 1002, 1003: o.mouse === 1003,
      1004: o.focus, 1006: o.mouseWords, 1049: Boolean(this.other), 2004: o.paste, 2026: o.held }[m];
  }

  // a mode of DEC's, or below 0 one of ANSI's
  set(m, on) {
    const o = this.mode;
    if (m === -4) o.insert = on;
    else if (m === -20) o.newline = on;
    else if (m === 1) o.arrows = on;
    else if (m === 6) { this.cur.origin = on; this.place(0, 0); }
    else if (m === 7) { o.wrap = on; if (!on) this.cur.last = false; }
    else if (m === 25) o.cursor = on;
    else if (m === 1000 || m === 1002 || m === 1003) o.mouse = on ? m : 0;
    else if (m === 1004) o.focus = on;
    else if (m === 1006) o.mouseWords = on;
    else if (m === 2004) o.paste = on;
    else if (m === 2026) o.held = on;
    else if (m === 1048) { if (on) this.save(); else this.restore(); }
    else if (m === 47 || m === 1047) this.swap(on);
    else if (m === 1049) {
      if (on && !this.other) { this.save(); this.swap(true); } else if (!on && this.other) { this.swap(false); this.restore(); }
    }
  }

  // the second screen of full screen programs, which keeps no past
  swap(on) {
    if (on === Boolean(this.other)) return;
    if (on) {
      this.other = { lines: this.lines, saved: this.saved, cur: { ...this.cur } };
      this.saved = null;
      this.lines = Array.from({ length: this.rows }, () => this.empty());
    } else {
      this.lines = this.other.lines;
      this.saved = this.other.saved;
      this.other = null;
    }
    this.top = 0;
    this.bottom = this.rows - 1;
    for (const l of this.lines) l.rev = ++this.revs;
  }

  style() {
    const cur = this.cur, p = this.nums;
    const sub = (i) => (this.subs >>> i) & 1;
    for (let i = 0; i < p.length; i++) {
      const n = Math.max(0, p[i]);
      // its own parts, which only an underline and a colour have
      let end = i + 1;
      while (end < p.length && sub(end)) end += 1;
      const parts = p.slice(i + 1, end).map((v) => Math.max(0, v));
      if (n === 38 || n === 48 || n === 58) {
        let colour = null;
        if (parts.length) {
          const rgb = parts.length >= 5 ? parts.slice(2, 5) : parts.slice(1, 4);
          colour = parts[0] === 5 ? palette(parts[1]) : parts[0] === 2 && rgb.length === 3 ? mixed(rgb) : null;
          i = end - 1;
        } else if (p[i + 1] === 5) {
          colour = palette(Math.max(0, p[i + 2] ?? 0));
          i += 2;
        } else if (p[i + 1] === 2) {
          colour = mixed([2, 3, 4].map((k) => Math.max(0, p[i + k] ?? 0)));
          i += 4;
        } else return;
        if (colour !== null && n === 38) this.ink(colour); else if (colour !== null && n === 48) this.paper(colour);
        continue;
      }
      i = end - 1;
      if (n === 0) { cur.ink = 0; cur.paper = 0; }
      else if (n === 4) this.look(UNDERLINE, parts[0] !== 0 || !parts.length);
      else if (n in ON) this.look(ON[n], true);
      else if (n === 22) { this.look(BOLD, false); this.look(DIM, false); }
      else if (n in OFF) this.look(OFF[n], false);
      else if (n === 8) cur.paper = (cur.paper | HIDDEN) >>> 0;
      else if (n === 28) cur.paper = (cur.paper & ~HIDDEN) >>> 0;
      else if (n >= 30 && n <= 37) this.ink(PALETTE | (n - 30));
      else if (n === 39) this.ink(0);
      else if (n >= 40 && n <= 47) this.paper(PALETTE | (n - 40));
      else if (n === 49) this.paper(0);
      else if (n >= 90 && n <= 97) this.ink(PALETTE | (n - 82));
      else if (n >= 100 && n <= 107) this.paper(PALETTE | (n - 92));
    }
  }

  ink(colour) { this.cur.ink = ((this.cur.ink & ~(COLOUR | KIND)) | colour) >>> 0; }

  paper(colour) { this.cur.paper = ((this.cur.paper & ~(COLOUR | KIND)) | colour) >>> 0; }

  look(bit, on) { this.cur.ink = (on ? this.cur.ink | bit : this.cur.ink & ~bit) >>> 0; }

  // ---- the screen ----

  reset() {
    this.state = GROUND;
    this.more = this.said = this.kind = "";
    this.nums = [];
    this.num = -1;
    this.subs = 0;
    this.letter = 0;
    this.other = null;
    this.saved = null;
    this.shape = 0;
    this.cur = fresh();
    this.mode = { wrap: true, cursor: true, insert: false, newline: false, arrows: false, keypad: false, mouse: 0, mouseWords: false, focus: false, paste: false, held: false };
    this.top = 0;
    this.bottom = this.rows - 1;
    this.tabs = Uint8Array.from({ length: this.cols }, (_, i) => +(i % 8 === 0));
    this.lines = Array.from({ length: this.rows }, () => this.empty());
  }

  // what a program that ended badly left, put right with the text kept
  soft() {
    Object.assign(this.mode, { wrap: true, cursor: true, insert: false, arrows: false, keypad: false });
    this.top = 0;
    this.bottom = this.rows - 1;
    const { x, y } = this.cur;
    this.cur = { ...fresh(), x, y };
    this.saved = null;
  }

  most() { return Math.min(LIMITS.lines, Math.floor(LIMITS.cells / this.cols)); }

  // an empty line, of `old`'s cells when they are the size
  empty(old = null, paper = 0) {
    const line = old?.cols === this.cols ? old : new Line(this.cols);
    if (line === old) { line.cells.fill(0); line.marks = null; line.wrapped = false; }
    if (paper) for (let i = 2; i < line.cells.length; i += CELL) line.cells[i] = paper;
    line.rev = ++this.revs;
    return line;
  }

  // the paper an emptied cell takes: the colour set now, and nothing else
  get bare() { return this.cur.paper & (COLOUR | KIND); }

  to(x, y) {
    this.cur.x = clamp(x, 0, this.cols - 1);
    this.cur.y = clamp(y, 0, this.rows - 1);
    this.cur.last = false;
  }

  // a place by its numbers, counted from the region's top while it says so
  place(x, y) {
    if (this.cur.origin) this.to(x, clamp(this.top + y, this.top, this.bottom)); else this.to(x, y);
  }

  save() { this.saved = { ...this.cur, sets: [...this.cur.sets] }; }

  restore() {
    this.cur = this.saved ? { ...this.saved, sets: [...this.saved.sets] } : fresh();
    const last = this.cur.last;
    this.to(this.cur.x, this.cur.y);
    this.cur.last = last && this.cur.x === this.cols - 1;
  }

  tab(n) {
    let x = this.cur.x;
    for (const d = Math.sign(n); n && x + d >= 0 && x + d < this.cols; n -= d) {
      do x += d; while (x > 0 && x < this.cols - 1 && !this.tabs[x]);
    }
    this.to(x, this.cur.y);
  }

  down() {
    this.cur.last = false;
    if (this.cur.y === this.bottom) this.scroll(this.top, this.bottom, 1);
    else if (this.cur.y < this.rows - 1) this.cur.y += 1;
  }

  up() {
    this.cur.last = false;
    if (this.cur.y === this.top) this.scroll(this.top, this.bottom, -1);
    else if (this.cur.y > 0) this.cur.y -= 1;
  }

  // the lines from `top` to `bottom` up by `n`, or down below 0. What goes
  // off the top of the whole screen is the past's
  scroll(top, bottom, n) {
    const count = Math.min(Math.abs(n), bottom - top + 1);
    for (let i = 0; i < count; i++) {
      let old;
      if (n > 0) {
        [old] = this.lines.splice(top, 1);
        if (top === 0 && !this.other) {
          const full = this.past.push(old, this.most());
          if (full) this.gone += 1;
          old = full;
        }
      } else [old] = this.lines.splice(bottom, 1);
      this.lines.splice(n > 0 ? bottom : top, 0, this.empty(old, this.bare));
    }
  }

  blank(from, to) { for (let y = from; y < to; y++) this.lines[y] = this.empty(this.lines[y], this.bare); }

  erase(line, from, to) {
    this.split(line, from);
    this.split(line, to);
    // to the end is also what a wider screen would show
    const end = to >= this.cols ? line.cols : to, paper = this.bare;
    for (let x = from; x < end; x++) {
      const at = x * CELL;
      line.cells[at] = 0; line.cells[at + 1] = 0; line.cells[at + 2] = paper;
      line.marks?.delete(x);
    }
    if (to >= this.cols) { line.wrapped = false; if (from <= this.cur.x) this.cur.last = false; }
    line.rev = ++this.revs;
  }

  // a wide character that column `x` would cut in two is emptied whole
  split(line, x) {
    if (x <= 0 || x >= line.cols || !(line.cells[x * CELL + 2] & TAIL)) return;
    for (const at of [(x - 1) * CELL, x * CELL]) {
      line.cells[at] = 0;
      line.cells[at + 2] = (line.cells[at + 2] & ~(WIDE | TAIL)) >>> 0;
    }
    line.marks?.delete(x - 1);
  }

  // room for `n` cells at `x`, the rest of the line moved right
  open(line, x, n) {
    n = Math.min(n, this.cols - x);
    this.split(line, x);
    this.split(line, this.cols - n);
    line.cells.copyWithin((x + n) * CELL, x * CELL, (this.cols - n) * CELL);
    this.moved(line, x, n);
    this.wipe(line, x, x + n);
  }

  // `n` cells at `x` taken out, the rest of the line moved left
  close(line, x, n) {
    n = Math.min(n, this.cols - x);
    this.split(line, x);
    this.split(line, x + n);
    line.cells.copyWithin(x * CELL, (x + n) * CELL, this.cols * CELL);
    this.moved(line, x + n, -n);
    this.wipe(line, this.cols - n, this.cols);
  }

  wipe(line, from, to) {
    for (let at = from * CELL; at < to * CELL; at += CELL) { line.cells[at] = 0; line.cells[at + 1] = 0; line.cells[at + 2] = this.bare; }
    line.wrapped = false;
    line.rev = ++this.revs;
  }

  // marks go with their characters
  moved(line, from, by) {
    if (!line.marks) return;
    const to = new Map();
    for (const [x, m] of line.marks) {
      if (x < from + Math.min(0, by)) to.set(x, m);
      else if (x >= from && x + by < this.cols) to.set(x + by, m);
    }
    line.marks = to.size ? to : null;
  }

  // DECALN: a screen full of E, to see where its edges are
  screenful() {
    this.top = 0;
    this.bottom = this.rows - 1;
    this.cur.origin = false;
    this.to(0, 0);
    this.blank(0, this.rows);
    for (const l of this.lines) for (let x = 0; x < this.cols; x++) l.cells[x * CELL] = 0x45;
  }

  // a screen's lines made `rows`, each at least as wide as the screen
  fit(screen, rows, past) {
    const { lines, cur } = screen;
    while (lines.length > rows) {
      const end = lines.at(-1);
      if (cur.y < lines.length - 1 && !Reader.textOf(end)) { lines.pop(); continue; }
      const line = lines.shift();
      if (past && this.past.push(line, this.most())) this.gone += 1;
      cur.y = Math.max(0, cur.y - 1);
      if (screen.saved) screen.saved.y = Math.max(0, screen.saved.y - 1);
    }
    while (lines.length < rows) {
      const line = past && this.past.length ? this.past.pop() : null;
      if (line) { lines.unshift(line); cur.y += 1; if (screen.saved) screen.saved.y += 1; } else lines.push(this.empty());
    }
    for (const l of lines) {
      if (l.cols < this.cols) { const cells = new Uint32Array(this.cols * CELL); cells.set(l.cells); l.cells = cells; }
      l.rev = ++this.revs;
    }
    cur.x = Math.min(cur.x, this.cols - 1);
    cur.y = clamp(cur.y, 0, rows - 1);
    cur.last = false;
  }
}

const ON = { 1: BOLD, 2: DIM, 3: ITALIC, 7: INVERSE, 9: STRIKE, 21: UNDERLINE };
const OFF = { 23: ITALIC, 24: UNDERLINE, 27: INVERSE, 29: STRIKE };
const palette = (n) => (n <= 255 ? PALETTE | n : null);
const mixed = ([r, g, b]) => (Math.max(r, g, b) <= 255 ? RGB | (r << 16) | (g << 8) | b : null);

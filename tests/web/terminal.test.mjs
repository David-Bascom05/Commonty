// The terminal's reader: what a machine prints, hostile or not, as a screen
//   node --test tests/web/terminal.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { Reader, LIMITS, CELL, COLOUR, KIND, PALETTE, RGB, BOLD, UNDERLINE, INVERSE, STRIKE, WIDE, TAIL } from "../../app/web/shared/terminal/reader.js";
import { width } from "../../app/web/shared/terminal/width.js";

const bytes = (s) => new TextEncoder().encode(s);
const made = (cols, rows, ...said) => { const r = new Reader(cols, rows); for (const s of said) r.write(typeof s === "string" ? bytes(s) : s); return r; };
const screen = (r) => r.lines.map((l) => Reader.textOf(l, 0, r.cols));
const all = (r) => Array.from({ length: r.length }, (_, i) => Reader.textOf(r.line(i)));
const cell = (r, x, y) => [...r.lines[y].cells.slice(x * CELL, x * CELL + CELL)];
const at = (r) => [r.cur.x, r.cur.y];

test("letters, line ends and what goes off the top", () => {
  const r = made(5, 2, "ab\r\ncdefgh\r\nij");
  assert.deepEqual(screen(r), ["h", "ij"]);
  assert.deepEqual(all(r), ["ab", "cdefg", "h", "ij"]);
  assert.deepEqual([0, 1, 2, 3].map((i) => r.line(i).wrapped), [false, true, false, false]);
  // the last column waits for the next letter before the line goes on
  const w = made(3, 2, "abc");
  assert.deepEqual([at(w), w.cur.last], [[2, 0], true]);
  w.write(bytes("\r\nd"));
  assert.deepEqual(screen(w), ["abc", "d"]);
  assert.deepEqual(screen(made(3, 1, "\x1b[?7labcdef")), ["abf"], "no wrapping: the last column takes each");
});

test("the cursor, erasing, and lines and letters put in and out", () => {
  assert.deepEqual(screen(made(6, 3, "one\r\ntwo\r\nsix\x1b[2;2HX\x1b[1;1H\x1b[K")), ["", "tXo", "six"]);
  assert.deepEqual(screen(made(6, 3, "one\r\ntwo\r\nsix\x1b[2;2H\x1b[J")), ["one", "t", ""]);
  assert.deepEqual(screen(made(6, 3, "one\r\ntwo\r\nsix\x1b[2;2H\x1b[1J")), ["", "  o", "six"]);
  assert.deepEqual(screen(made(6, 3, "one\r\ntwo\r\nsix\x1b[1;1H\x1b[L")), ["", "one", "two"]);
  assert.deepEqual(screen(made(6, 3, "one\r\ntwo\r\nsix\x1b[1;1H\x1b[M")), ["two", "six", ""]);
  assert.deepEqual(screen(made(6, 1, "abcdef\x1b[1;2H\x1b[2P")), ["adef"]);
  assert.deepEqual(screen(made(6, 1, "abcdef\x1b[1;2H\x1b[2@")), ["a  bcd"]);
  assert.deepEqual(screen(made(6, 1, "abcdef\x1b[1;2H\x1b[2X")), ["a  def"]);
  assert.deepEqual(screen(made(8, 1, "a\x1b[5b")), ["aaaaaa"]);
  assert.deepEqual(at(made(20, 1, "a\tb\t\x1b[Z")), [8, 0]);
});

test("a region scrolls alone, and only the top of the screen is the past", () => {
  const r = made(4, 4, "1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[3;1H\n");
  assert.deepEqual(screen(r), ["1", "3", "", "4"]);
  assert.equal(r.past.length, 0);
  r.write(bytes("\x1b[2;1H\x1bM"));
  assert.deepEqual(screen(r), ["1", "", "3", "4"]);
});

test("the second screen comes and goes with the first kept", () => {
  const r = made(8, 3, "$ vim\r\n\x1b[?1049h\x1b[2J\x1b[Hfile\r\n~\r\n~\r\n~");
  assert.deepEqual(screen(r), ["~", "~", "~"]);
  assert.equal(r.past.length, 0, "it keeps no past");
  r.resize(8, 2);
  r.write(bytes("\x1b[?1049l$ "));
  assert.deepEqual(screen(r), ["$ vim", "$ "]);
});

test("colours and looks, both ways of writing them", () => {
  const ink = (s) => cell(made(4, 1, `\x1b[${s}mx`), 0, 0)[1];
  assert.equal(ink("31"), PALETTE | 1);
  assert.equal(ink("97"), PALETTE | 15);
  assert.equal(ink("38;5;200"), PALETTE | 200);
  for (const s of ["38;2;1;2;3", "38:2:1:2:3", "38:2::1:2:3"]) assert.equal(ink(s), RGB | 0x010203, s);
  assert.equal(ink("1;4;7;9") >>> 0, (BOLD + UNDERLINE + INVERSE + STRIKE) >>> 0);
  assert.equal(ink("4:3"), UNDERLINE);
  assert.equal(ink("4;4:0"), 0);
  assert.equal(ink("1;31;0"), 0);
  assert.equal(ink("38;5;999;38;2;300;0;0"), 0, "no such colour");
  assert.equal(ink("58;2;1;2;3;31"), PALETTE | 1, "an underline's own colour is read past");
  assert.equal(ink(">4;1"), 0, "not a colour: a keyboard's setting");
  // emptied cells take the paper set
  const r = made(4, 1, "\x1b[44m\x1b[K");
  assert.equal(cell(r, 3, 0)[2], PALETTE | 4);
});

test("wide letters, marks on letters, and what is never shown", () => {
  assert.deepEqual([0x61, 0xe9, 0x4e2d, 0xff21, 0x1f600, 0x301, 0x200d, 0x202e, 0x9b, 0x2028, 0xe0041].map(width), [1, 1, 2, 2, 2, 0, 0, -1, -1, -1, -1]);
  const r = made(6, 2, "a中b文");
  assert.deepEqual(screen(r), ["a中b文", ""]);
  assert.ok(cell(r, 1, 0)[2] & WIDE && cell(r, 2, 0)[2] & TAIL);
  // over half of one, the other half goes too
  assert.deepEqual(screen(made(6, 1, "a中b\x1b[1;3HX")), ["a Xb"]);
  assert.deepEqual(screen(made(6, 1, "a中b\x1b[1;2HX")), ["aX b"]);
  assert.deepEqual(screen(made(6, 1, "a中b\x1b[1;3H\x1b[@")), ["a   b"]);
  assert.deepEqual(screen(made(6, 1, "a中b\x1b[1;3H\x1b[P")), ["a b"]);
  // one that does not fit goes whole to the next line
  assert.deepEqual(screen(made(4, 2, "abc中")), ["abc", "中"]);
  assert.deepEqual(screen(made(4, 1, "e\u0301x")), ["e\u0301x"]);
  assert.equal([...screen(made(4, 1, `e${"\u0301".repeat(500)}`))[0]].length, 1 + LIMITS.marks);
  assert.deepEqual(screen(made(12, 1, "abc\u202etxt.exe")), ["abctxt.exe"], "text is never turned around");
});

test("bytes that are not text, and a sequence cut anywhere", () => {
  assert.deepEqual(screen(made(6, 1, new Uint8Array([0x61, 0xff, 0xc3, 0x28]))), ["a\ufffd\ufffd("]);
  const said = bytes("a\x1b[1;31m中\x1b]0;name\x1b\\e\u0301\x1b[2;3H\x1b(0qx\x1b(B\x1b[38:2::1:2:3m😀");
  const whole = made(10, 3, said);
  for (let i = 1; i < said.length; i++) assert.deepEqual(state(made(10, 3, said.slice(0, i), said.slice(i))), state(whole), `cut at ${i}`);
  assert.deepEqual(state(made(10, 3, ...[...said].map((b) => new Uint8Array([b])))), state(whole));
  assert.equal(screen(whole)[1], "  ─│😀");
});

// what the machine may ask, and nothing it said among the answers: what is
// answered is typed at its prompt, so a file shown with cat could type there
test("an answer is only ever fixed words and numbers", () => {
  const ANSWERS = /^(\x1b\]1[01];rgb:[0-9a-f/]{14}\x1b\\|\x1b\[\?62;22c|\x1b\[>0;0;0c|\x1b\[0n|\x1b\[\d+;\d+R|\x1b\[\?\d+;[012]\$y)*$/;
  const r = made(20, 5, "\x1b]2;rm -rf ~\n\x07\x1b[c\x1b[>c\x1b[5n\x1b[3;4H\x1b[6n\x1b[?25$p\x1b[?9999$p");
  assert.equal(r.take(), "\x1b[?62;22c\x1b[>0;0;0c\x1b[0n\x1b[3;4R\x1b[?25;1$y\x1b[?9999;0$y");
  assert.equal(r.take(), "", "once");
  // the title, a setting, a colour, the clipboard, the window's size, a
  // termcap, the version: asked for, and not answered
  for (const ask of ["\x1b[21t", "\x1b[20t", "\x1b[18t", "\x1b[14t", "\x1bP$qm\x1b\\", "\x1bP+q544e\x1b\\", "\x1b]10;red\x07", "\x1b]11;?;x\x07", "\x1b]12;?\x07", "\x1b]4;1;?\x07",
    "\x1b]52;c;?\x07", "\x1b[>q", "\x1b[?u", "\x05", "\x1bZ", "\x1b[x"]) assert.equal(made(20, 5, "\x1b]2;evil\x07", ask).take(), "", JSON.stringify(ask));
  // its own two colours, whatever was printed: a program asks if it is dark
  r.write(bytes("\x1b]11;#ffffff\x07\x1b[47m\x1b]10;?\x07\x1b]11;?\x1b\\"));
  assert.equal(r.take(), "\x1b]10;rgb:d4d4/d4d4/d4d4\x1b\\\x1b]11;rgb:1010/1212/1414\x1b\\");
  r.write(bytes("\x1b[6n".repeat(100_000)));
  const said = r.take();
  assert.ok(said.length <= LIMITS.answers && ANSWERS.test(said));
});

test("a name for the window is plain, short text; links and the clipboard are read past", () => {
  assert.equal(made(9, 1, "\x1b]0;a\u202eb\x9bc中\x07").title, "abc中");
  assert.equal(made(9, 1, `\x1b]2;${"x".repeat(1e6)}\x07`).title.length, LIMITS.title);
  assert.deepEqual(screen(made(9, 1, "\x1b]8;;https://bad.example\x1b\\here\x1b]8;;\x1b\\")), ["here"]);
  assert.deepEqual(screen(made(9, 1, "\x1b]52;c;cm0gLXJm\x07ok\x1bP1;2|junk\x1b\\\x1b_x\x1b\\\x1bkname\x1b\\!")), ["ok!"]);
  assert.deepEqual(screen(made(30, 1, "<img src=x onerror=alert(1)>")), ["<img src=x onerror=alert(1)>"], "markup is letters");
});

test("a flood is held to the limits", () => {
  const r = made(20, 5);
  const lines = bytes(Array.from({ length: 1000 }, (_, i) => `line ${i}\r\n`).join(""));
  for (let i = 0; i < 25; i++) r.write(lines);
  assert.equal(r.past.length, LIMITS.lines);
  assert.equal(r.gone + r.past.length + r.rows, 25_001);
  assert.equal(Reader.textOf(r.line(r.length - 2)), "line 999");
  // wide screens keep fewer lines, so the cells kept have a limit
  const w = made(1000, 3);
  w.write(bytes("\n".repeat(6000)));
  assert.equal(w.past.length, LIMITS.cells / 1000);
  w.write(bytes("\x1b[3J"));
  assert.equal(w.past.length, 0);
  // marks, the only thing beside the cells
  const m = made(1000, 3);
  for (let i = 0; i < 150; i++) m.write(bytes("e\u0301".repeat(1000)));
  assert.ok(m.past.marked <= LIMITS.marked && m.past.marked > 0);
  // numbers past anything
  assert.deepEqual(at(made(9, 3, "\x1b[99999999999999999999;99999999999999999999H")), [8, 2]);
  assert.deepEqual(screen(made(9, 1, `\x1b[${"1;".repeat(5000)}1mx`)), ["x"]);
  const huge = new Reader(1e9, 1e9);
  assert.deepEqual([huge.cols, huge.rows], [LIMITS.cols, LIMITS.rows]);
});

test("another size: nothing printed is lost, and it comes back", () => {
  const r = made(10, 4, "0123456789\r\ntwo\r\nthree\r\n$ ");
  r.resize(5, 2);
  assert.deepEqual(screen(r), ["three", "$ "]);
  r.resize(10, 4);
  assert.deepEqual(screen(r), ["0123456789", "two", "three", "$ "]);
  assert.deepEqual(at(r), [2, 3]);
});

// all a reader holds that shows
function state(r) {
  return { at: at(r), cur: { ...r.cur }, title: r.title, answers: r.answers, bells: r.bells, mode: { ...r.mode }, gone: r.gone, top: r.top, bottom: r.bottom,
    lines: Array.from({ length: r.length }, (_, i) => { const l = r.line(i); return [[...l.cells], [...(l.marks ?? [])], l.wrapped]; }) };
}

// what must hold after any bytes at all
function sound(r, why) {
  assert.equal(r.lines.length, r.rows, why);
  assert.ok(r.cur.x >= 0 && r.cur.x < r.cols && r.cur.y >= 0 && r.cur.y < r.rows, why);
  assert.ok(r.top >= 0 && r.top <= r.bottom && r.bottom < r.rows, why);
  assert.ok(r.answers.length <= LIMITS.answers && r.title.length <= 2 * LIMITS.title && r.past.length <= r.most(), why);
  for (let i = 0; i < r.length; i++) {
    const l = r.line(i);
    for (let x = 0; x < l.cols; x++) {
      const cp = l.cells[x * CELL], look = l.cells[x * CELL + 2];
      if (cp) assert.ok(width(cp) > 0, `${why}: ${cp.toString(16)} is shown`);
      if (look & TAIL) assert.ok(x > 0 && l.cells[x * CELL - 1] & WIDE, `${why}: a half alone at ${x}`);
      if (look & WIDE && x + 1 < l.cols) assert.ok(l.cells[x * CELL + 5] & TAIL, `${why}: a half alone at ${x}`);
      for (const c of [l.cells[x * CELL + 1], look]) assert.ok((c & KIND) !== KIND && ((c & KIND) || !(c & COLOUR)), why);
    }
    for (const [x, m] of l.marks ?? []) assert.ok(l.cells[x * CELL] && [...m].length <= LIMITS.marks, `${why}: marks on nothing at ${x}`);
  }
}

test("any bytes at all: always a sound screen, the same however they are cut", () => {
  let seed = 20261225;
  const some = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
  const PARTS = ["\x1b", "\x1b[", "\x1b]", "\x1bP", "\x1b\\", "\x07", "\x18", "\r", "\n", "\t", "\b", "\x0e", "\x0f", ";", ":", "?", ">", "!", "$", " ", "0", "1", "2", "9", "25", "1049", "65536",
    "中", "e\u0301", "\u0301", "😀", "\u202e", "\x9b", "abc", "x".repeat(30), "\x1b[?1049h", "\x1b[?1049l", "\x1b[?47h", "\x1b[?47l", "\x1b[4h", "\x1b[4l", "\x1b[?6h", "\x1b[?7l", "\x1b[?7h", "\x1b(0", "\x1b(B",
    "\x1b[2;4r", "\x1b[r", "\x1b7", "\x1b8", "\x1bM", "\x1bD", "\x1bc", "\x1b#8", "\x1b[!p", "\x1b[31;44m", "\x1b[38:2::1:2:3m"];
  for (let run = 0; run < 150; run++) {
    const cols = 2 + some(14), rows = 1 + some(6), said = [];
    for (let i = 0; i < 120; i++) {
      const kind = some(10);
      if (kind === 0) said.push(some(256));
      else if (kind < 5) said.push(...bytes(`\x1b[${some(8)};${some(20)}${String.fromCharCode(0x40 + some(63))}`));
      else said.push(...bytes(PARTS[some(PARTS.length)]));
    }
    const one = made(cols, rows, new Uint8Array(said)), cut = new Reader(cols, rows);
    for (let i = 0; i < said.length;) { const n = 1 + some(7); cut.write(new Uint8Array(said.slice(i, i + n))); i += n; }
    sound(one, `run ${run}`);
    assert.deepEqual(state(cut), state(one), `run ${run}, cut`);
    for (let i = 0; i < 4; i++) {
      one.resize(2 + some(20), 1 + some(9));
      sound(one, `run ${run}, resized`);
      one.write(new Uint8Array(said.slice(some(said.length))));
      sound(one, `run ${run}, resized and written`);
    }
  }
});

// What real programs print, kept as they printed it, and the screen tmux
// made of the same bytes (terminal/record.py)
const kept = new URL("./terminal/", import.meta.url);
for (const name of readdirSync(kept).filter((n) => n.endsWith(".bytes")).map((n) => n.slice(0, -6))) {
  test(`the screen of ${name}, as tmux reads it`, () => {
    const r = made(80, 24, readFileSync(new URL(`${name}.bytes`, kept)));
    assert.deepEqual(screen(r).map((l) => l.trimEnd()), readFileSync(new URL(`${name}.screen`, kept), "utf8").split("\n").slice(0, 24));
  });
}

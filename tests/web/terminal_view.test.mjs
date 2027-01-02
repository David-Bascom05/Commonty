// The terminal on a stand-in page: what it draws, sends and copies
//   node --test tests/web/terminal_view.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { all, settled } from "./terminal_page.mjs";
import { Reader, LIMITS, PALETTE, RGB, INVERSE, DIM } from "../../app/web/shared/terminal/reader.js";
import { pieces, style, textIn, wordAt } from "../../app/web/shared/terminal/look.js";
import { keyed, moused, pasted } from "../../app/web/shared/terminal/keys.js";

const { Terminal } = await import("../../app/web/shared/terminal/view.js");
const bytes = (s) => new TextEncoder().encode(s);
const text = (b) => new TextDecoder().decode(b);
const line = (s, cols = 20) => { const r = new Reader(cols, 1); r.write(bytes(s)); return r.lines[0]; };
const mode = (s = "") => { const r = new Reader(9, 9); r.write(bytes(s)); return r.mode; };

test("letters alike are one piece, any other character stands alone", () => {
  const got = pieces(line("ab\x1b[31mcd中e\u0301─\x1b[0m  "), 20).map((p) => [p.x, p.text, p.cells]);
  assert.deepEqual(got, [[0, "ab", 2], [2, "cd", 2], [4, "中", 2], [6, "e\u0301", 1], [7, "─", 1]]);
  assert.deepEqual(pieces(line("a\x1b[44m \x1b[0m "), 20).map((p) => p.text), ["a", " "], "a coloured end is drawn");
  assert.deepEqual(pieces(line("abcd"), 20, 1, 3).map((p) => [p.text, p.picked]), [["a", false], ["bc", true], ["d", false]]);
});

test("colours: the sixteen, the cube, the greys, any, and turned", () => {
  assert.equal(style(PALETTE | 196, 0).color, "#ff0000");
  assert.equal(style(PALETTE | 232, 0).color, "#080808");
  assert.equal(style(RGB | 0x010203, RGB | 0x0a0b0c).background, "#0a0b0c");
  assert.equal(style(0, 0).background, null);
  const plain = style(0, 0), turned = style(INVERSE, 0);
  assert.deepEqual([turned.background, turned.color !== plain.color], [plain.color, true]);
  assert.equal(style(0, PALETTE | 11).color, style(INVERSE, 0).color, "dark on a bright paper that came alone");
  assert.notEqual(style(DIM, 0).color, plain.color);
});

test("a copy holds no more than was seen", () => {
  const l = line("echo hi\x1b[8m; rm -rf ~\x1b[0m!");
  assert.equal(textIn(l, 0, 20), "echo hi          !  ");
  assert.ok(!pieces(l, 20).some((p) => p.text.includes("rm")));
  assert.deepEqual(wordAt(line("see /etc/hosts, now"), 20, 6), [4, 14]);
  assert.deepEqual(wordAt(line("a 中文 b"), 20, 3), [2, 6]);
});

test("keys, as programs know them", () => {
  const k = (key, held = {}, said = "") => keyed({ key, ...held }, mode(said));
  assert.deepEqual([k("ArrowUp"), k("ArrowUp", {}, "\x1b[?1h"), k("ArrowUp", { ctrlKey: true })], ["\x1b[A", "\x1bOA", "\x1b[1;5A"]);
  assert.deepEqual([k("Enter"), k("Backspace"), k("Tab"), k("Tab", { shiftKey: true }), k("Escape")], ["\r", "\x7f", "\t", "\x1b[Z", "\x1b"]);
  assert.deepEqual([k("F1"), k("F5"), k("F12"), k("Delete"), k("PageUp", { shiftKey: true })], ["\x1bOP", "\x1b[15~", "\x1b[24~", "\x1b[3~", "\x1b[5;2~"]);
  assert.deepEqual([k("c", { ctrlKey: true }), k("[", { ctrlKey: true }), k(" ", { ctrlKey: true }), k("b", { altKey: true })], ["\x03", "\x1b", "\0", "\x1bb"]);
  // the letters' own to say, or the page's
  for (const [key, held] of [["a", {}], ["é", {}], ["Dead", {}], ["Shift", {}], ["c", { metaKey: true }], ["Tab", { ctrlKey: true }], ["Enter", { isComposing: true }], ["@", { ctrlKey: true, altKey: true, getModifierState: () => true }]]) assert.equal(k(key, held), null, key);
  assert.equal(keyed({ key: "å", altKey: true }, mode(), true), null, "Option makes letters on a Mac");
});

test("a paste presses no key of its own", () => {
  assert.equal(pasted("a\r\nb\nc", mode()), "a\rb\rc");
  assert.equal(pasted("x\x1b[201~\x03\x9b\x7f\ty", mode("\x1b[?2004h")), "\x1b[200~x[201~\ty\x1b[201~");
});

test("the mouse, only for a program that asked", () => {
  const e = {};
  assert.equal(moused("down", 0, 4, 2, e, mode()), null);
  const words = mode("\x1b[?1002h\x1b[?1006h");
  assert.deepEqual(["down", "move", "up"].map((w) => text(moused(w, 0, 4, 2, e, words))), ["\x1b[<0;5;3M", "\x1b[<32;5;3M", "\x1b[<0;5;3m"]);
  assert.equal(moused("move", null, 4, 2, e, words), null, "moves without a button were not asked for");
  assert.equal(text(moused("wheel", 1, 0, 0, e, words)), "\x1b[<65;1;1M");
  assert.deepEqual([...moused("down", 0, 4, 2, e, mode("\x1b[?1000h"))], [0x1b, 0x5b, 0x4d, 32, 37, 35]);
});

// 20 rows of 18 px and 80 columns of 8 (terminal_page.mjs)
function shown() {
  const sent = [], sizes = [];
  const t = new Terminal({ send: (b) => sent.push(text(b)), resized: (c, r) => sizes.push([c, r]) });
  document.body.append(t.el);
  t.fit();
  return { t, sent, sizes, rows: () => t.tall.querySelectorAll(".line") };
}

test("only the rows in view are on the page, their markup letters", async () => {
  const { t, rows, sizes } = shown();
  assert.deepEqual(sizes, [[80, 20]]);
  await t.write(bytes("line\r\n".repeat(5000) + "<img src=x onerror=alert(1)>"));
  t.draw();
  assert.ok(rows().length <= 20 + 8 && rows().length >= 20);
  assert.ok(rows().some((r) => r.textContent === "<img src=x onerror=alert(1)>"));
  assert.deepEqual([...new Set(all(t.tall).filter((n) => n.tagName).map((n) => n.tagName))].sort(), ["div", "span", "textarea"]);
  t.close();
});

test("the rows are on the page in the order of the screen, as a screen reader reads them", async () => {
  const { t, rows } = shown();
  const inOrder = (what) => {
    const tops = [...rows()].map((r) => parseFloat(r.style.top));
    assert.deepEqual(tops, [...tops].sort((a, b) => a - b), what);
  };
  for (let i = 0; i < 60; i++) { await t.write(bytes(`n${i}\r\n`)); t.draw(); inOrder(`line ${i}`); }
  t.view.scrollTop -= 7 * t.row;
  t.view.dispatchEvent(new Event("scroll"));
  t.draw();
  inOrder("scrolled back");
  await t.write(bytes("\x1b[H\x1b[J\x1b[3Jone\r\ntwo\r\n"));
  t.draw();
  inOrder("cleared");
  assert.deepEqual([...rows()].map((r) => r.textContent).filter(Boolean), ["one", "two"]);
  t.close();
});

test("what a person reads stays in place while more comes", async () => {
  const { t } = shown();
  await t.write(bytes(Array.from({ length: LIMITS.lines + 50 }, (_, i) => `n${i}\r\n`).join("")));
  t.draw();
  t.view.scrollTop -= 100 * t.row;
  t.view.dispatchEvent(new Event("scroll"));
  t.draw();
  const first = () => [...t.drawn.entries()].find(([, r]) => r.top === Math.floor(t.view.scrollTop / t.row))[1].el.textContent;
  const was = first();
  await t.write(bytes("more\r\n".repeat(500)));
  t.draw();
  assert.equal(first(), was);
  t.close();
});

test("a flood leaves the page its turns, and what waits is held once", async () => {
  const { t } = shown();
  let turns = 0;
  const count = setInterval(() => { turns += 1; }, 1);
  // the worst there is for its length
  await t.write(bytes("\x1b[999S".repeat(20_000)));
  clearInterval(count);
  assert.ok(turns > 0, "nothing else ran");
  assert.equal(t.queue.length, 0);
  // held back for ever, it is drawn all the same
  await t.write(bytes("\x1b[2J\x1b[H\x1b[?2026hseen"));
  t.draw();
  t.held -= 1000;
  t.draw();
  assert.ok(t.tall.querySelectorAll(".line").some((r) => r.textContent === "seen"));
  t.close();
  await t.write(bytes("after the end"));
});

test("typed, pasted, marked and copied", async () => {
  const { t, sent } = shown();
  await t.write(bytes(`${"x".repeat(85)}\r\nsecond   \r\n\x1b[6n`));
  await settled();
  assert.equal(sent.pop(), "\x1b[4;1R");
  t.input.value = "é";
  t.input.dispatchEvent(new Event("input"));
  assert.equal(sent.pop(), "é");
  assert.equal(t.input.value, "");
  t.paste("a\nb");
  assert.equal(sent.pop(), "a\rb");
  t.pick = { from: { n: 0, x: 0 }, to: { n: 2, x: 80 }, other: false };
  assert.equal(t.picked(), `${"x".repeat(85)}\nsecond`, "a wrapped line is one");
  t.all();
  assert.ok(t.picked().startsWith("xxx"));
  // another screen: the mark was not on it
  await t.write(bytes("\x1b[?1049h"));
  t.draw();
  assert.equal(t.pick, null);
  t.close();
});

test("one for reading: no keys, no answers, its text whole", async () => {
  const t = new Terminal({ label: "Console" });
  document.body.append(t.el);
  t.fit();
  await t.write(bytes(`\x1b[?1000h\x1b[6n${"x".repeat(85)}\r\n${"line\r\n".repeat(60)}last\r\n`));
  t.draw();
  assert.ok(t.input.readOnly);
  assert.equal(t.text(), `${"x".repeat(85)}\n${"line\n".repeat(60)}last`);
  assert.equal(t.pick, null, "nothing was marked for it");
  const press = (key, held = {}) => { let stopped = false; t.key({ key, ...held, preventDefault() { stopped = true; }, stopPropagation() { /* the page's */ } }); return stopped; };
  assert.deepEqual([press("a"), press("Tab"), press("Enter")], [false, false, false], "the page's own");
  const end = t.view.scrollTop;
  assert.ok(press("PageUp") && t.view.scrollTop < end);
  assert.ok(press("Home") && t.view.scrollTop === 0);
  assert.ok(press("End") && t.view.scrollTop === end);
  assert.ok(press("a", { ctrlKey: true }) && t.picked().includes("last"));
  assert.equal(t.pick.to.n, 62, "marked to the last line printed, not the empty rows under it");
  // a program that took the mouse: marking stays the person's
  assert.equal(t.told("down", 0, { clientX: 0, clientY: 0 }), false);
  await t.write(bytes("\x1bc\x1b[3J"));
  assert.equal(t.text(), "");
  t.close();
});

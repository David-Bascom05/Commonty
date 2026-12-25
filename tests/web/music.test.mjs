// Music's page: an answer that comes for a song or a panel no longer there
// draws nothing; lyrics without a player's status stand from the start
//   node --test tests/web/music.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/music/music.js", import.meta.url), "utf8");
function cut(from) {
  const a = text.indexOf(from);
  const b = text.indexOf("\n}\n", a) + 3;
  assert.ok(a > 0 && b > a, `${from} is where this test looks`);
  return text.slice(a, b);
}

// a page of stand-ins: what is appended is connected until removed
function node(tag, props = {}) {
  const n = { tag, ...props, children: [], parent: null, isConnected: false };
  n.append = (...cs) => { for (const c of cs.filter(Boolean)) { c.parent = n; c.isConnected = n.isConnected; n.children.push(c); } };
  n.remove = () => { if (n.parent) n.parent.children = n.parent.children.filter((c) => c !== n); n.parent = null; n.isConnected = false; };
  n.querySelector = (sel) => {
    const all = (x) => x.children.flatMap((c) => [c, ...all(c)]);
    return all(n).find((c) => (sel === "p" ? c.tag === "p" : sel.startsWith(".") && (c.className ?? "").split(" ").includes(sel.slice(1)))) ?? null;
  };
  return n;
}
const el = (tag, props = {}, ...children) => { const n = node(tag, props); n.append(...children); return n; };

function music() {
  const page = node("div");
  page.isConnected = true;
  let answer;
  const ask = () => new Promise((ok) => { answer = ok; });
  const m = new Function("el", "page", "ask", "songs", "play", `let status = null, panel = null;
    ${cut("function drawPanel() {")}
    return { drawPanel, set: (s, p) => { status = s; panel = p; } };`)(el, page, ask, () => new Map(), () => {});
  return { ...m, page, lyrics: (l) => answer(l) };
}
const settled = () => new Promise((ok) => setImmediate(ok));
const LYRICS = { synced: [[0, "one"], [5000, "two"]] };

test("lyrics that come once the player has stopped draw nothing and throw nothing", async () => {
  const m = music();
  m.set({ track: "t1", ms: 6000, order: [], queue: [], at: 0 }, "lyrics");
  m.drawPanel();
  m.set(null, "lyrics");
  m.lyrics(LYRICS);
  await settled();
  const box = m.page.querySelector(".mu-panel-over");
  assert.ok(!box || !box.children.some((c) => c.text === "one"), "nothing drawn for a song no longer there");
});

test("lyrics for a song that is no longer the one playing draw nothing", async () => {
  const m = music();
  m.set({ track: "t1", ms: 6000, order: [], queue: [], at: 0 }, "lyrics");
  m.drawPanel();
  m.set({ track: "t2", ms: 0, order: [], queue: [], at: 0 }, "lyrics");
  m.lyrics(LYRICS);
  await settled();
  assert.ok(!m.page.querySelector(".mu-panel-over").children.some((c) => c.text === "one"));
});

test("lyrics for the song playing are drawn, the lines already sung marked", async () => {
  const m = music();
  m.set({ track: "t1", ms: 6000, order: [], queue: [], at: 0 }, "lyrics");
  m.drawPanel();
  m.lyrics(LYRICS);
  await settled();
  const lines = m.page.querySelector(".mu-panel-over").children.filter((c) => c.tag === "p");
  assert.deepEqual(lines.map((l) => [l.text, l.className]), [["one", "past"], ["two", "past"]]);
});

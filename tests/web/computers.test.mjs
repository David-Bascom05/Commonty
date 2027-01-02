// Computers' numbers: a little is never told as none, what its box did not say
// is unknown, never 0, their age is said from a minute on, and a look that
// finds no connection is made again at once
//   node --test tests/web/computers.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/computers/computers.js", import.meta.url), "utf8");
function cut(from) {
  const a = text.indexOf(from);
  const b = text.indexOf("\n}\n", a) + 3;
  assert.ok(a > 0 && b > a, `${from} is where this test looks`);
  return text.slice(a, b);
}
const el = (tag, props = {}, ...children) => ({ tag, style: {}, ...props, children });
const { share, bar } = new Function("el", `${cut("function share(n) {")}${cut("function bar(label")}return { share, bar };`)(el);
const shown = (...a) => {
  const [head, track] = bar("CPU", ...a).children;
  return { said: head.children[1].text, now: track.ariaValueNow, read: track.ariaValueText, width: track.children[0].style.width };
};

test("a share in words", () => {
  assert.deepEqual([0, 0.0004, 0.0099, 0.01, 0.234, 0.999, 1, 3].map(share),
    ["under 1%", "under 1%", "under 1%", "1%", "23%", "100%", "100%", "100%"]);
  assert.deepEqual([null, undefined, NaN, "0.5"].map(share), ["unknown", "unknown", "unknown", "unknown"]);
});

test("an idle machine's bar, one not known and one that does not run", () => {
  assert.deepEqual(shown(0.004), { said: "under 1%", now: "0", read: "under 1%", width: "0.4%" });
  assert.deepEqual(shown(null), { said: "unknown", now: undefined, read: "unknown", width: "0%" });
  assert.deepEqual(shown(undefined), { said: "", now: undefined, read: "not running", width: "0%" });
  assert.equal(shown(0.5, "cp-meter", "4 of 8 GB").said, "4 of 8 GB");
  assert.equal(shown(null, "cp-meter", "4 of 8 GB").said, "unknown");
});

test("how old the numbers are, said from a minute on", () => {
  const { aged } = new Function(`${cut("function uptime(since) {")}${text.match(/^const AGED = .*$/m)[0]}\n${text.match(/^const aged = .*$/m)[0]}\nreturn { aged };`)();
  const old = (s, state = "running") => aged({ state }, { running: true, at: Date.now() / 1000 - s });
  assert.deepEqual([0, 5, 58, 61, 200, 7300].map((s) => old(s)), ["", "", "", "1 min ago", "3 min ago", "2 h ago"]);
  assert.equal(old(200, "stopped"), "");
});

// `answers`: what each ask gives in turn, the last one again and again: a
// number, or "no" and after how many ms it says so
function looker(answers) {
  const nows = new Map();
  let asks = 0;
  const ask = async () => {
    const a = answers[Math.min(asks++, answers.length - 1)];
    if (typeof a === "number") return { cpu: a };
    await new Promise((r) => setTimeout(r, a.no));
    throw new Error("not connected to the fleet");
  };
  const { look } = new Function("nows", "looking", "ask", `let sitting = 0;\n${text.match(/^const AT_ONCE = .*$/m)[0]}\n${cut("export function look(c) {").replace("export ", "")}return { look };`)(nows, new Map(), ask);
  return { look, nows, asks: () => asks };
}

test("a look before the app is connected is made again until it is", async () => {
  const l = looker([{ no: 0 }, { no: 0 }, 0.3]);
  const at = Date.now();
  await Promise.all([l.look({ id: "a" }), l.look({ id: "a" })]);
  assert.deepEqual([l.asks(), l.nows.get("a").cpu], [3, 0.3]);
  assert.ok(Date.now() - at < 1500);
});

test("a box that took its time to fail is left to the page's next turn", async () => {
  const l = looker([{ no: 300 }]);
  await l.look({ id: "a" });
  assert.deepEqual([l.asks(), l.nows.size], [1, 0]);
});

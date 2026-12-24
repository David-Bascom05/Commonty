import test from "node:test";
import assert from "node:assert/strict";
import { change } from "./take.js";
import { sender, unsaved } from "./edits.js";

// an app with one page's edits: `mode` says what it does with the next command
function app() {
  const a = { mode: "ok", took: [], asked: [], shown: null, timers: [], never: new Set() };
  a.ask = async ({ page, edits, each }) => {
    assert.equal(each, true);
    a.asked.push(edits.length);
    if (a.mode === "locked") throw "locked";
    if (a.mode === "behind") return { wait: "Pages reads your pages from your boxes first" };
    if (a.mode === "breaks") throw "Pages could not be opened";
    let done = 0;
    for (const e of edits) {
      if (a.never.has(e.block)) return { done, why: "no such block" };
      a.took.push(`${page} ${e.do} ${e.block ?? e.new} ${e.text ?? ""}`.trim());
      done++;
    }
    return a.mode === "full" ? { done, unwritten: "No space left on device" } : { done };
  };
  a.s = sender(a.ask, (s) => { a.shown = s; }, (f) => { a.timers.push(f); return a.timers.length; });
  a.tick = async () => { for (const f of a.timers.splice(0)) f(); await a.s.flush(); };
  return a;
}
const text = (block, t) => ({ do: "set_text", block, text: t });

test("typing goes out at once, a frame's edits in one command", async () => {
  const a = app();
  for (const b of ["1", "2", "3"]) a.s.push("p", text(b, "x"));
  await a.s.flush();
  assert.deepEqual([a.asked, a.took.length, a.timers.length, a.shown], [[3], 3, 0, null]);
});

for (const mode of ["behind", "breaks"]) test(`${mode}: all stay in order, over leaving the page, and go once`, async () => {
  const a = app();
  a.mode = mode;
  a.s.push("p", { do: "split", block: "1", new: "n" });
  await a.s.flush();
  a.s.push("p", text("n", "a"), undefined, "");
  a.s.push("p", text("n", "ab"), undefined, "a");
  a.s.push("q", text("9", "z"));
  await a.s.flush();
  assert.ok(a.s.waits("p") && a.s.waits("q") && a.s.pending());
  assert.match(unsaved(a.shown), /kept in this window/);
  assert.deepEqual(a.took, []);
  assert.equal(a.timers.length, 1, "one timer, however often it was tried");
  a.mode = "ok";
  await a.tick();
  assert.deepEqual(a.took, ["p split 1", "p set_text n ab", "q set_text 9 z"]);
  assert.equal(unsaved(a.shown), "");
  await a.tick();
  assert.equal(a.took.length, 3);
});

test("edits that wait are kept by the app: all of them, in order, and again after each change", async () => {
  const a = app(), kept = [];
  let room = true;
  const s = sender(async (c) => {
    if (c.do !== "hold") return a.mode === "behind" ? { wait: "One of your pages cannot be read", hold: true } : { done: c.edits.length };
    if (!room) throw "No space left on device";
    kept.push(c.edits.map((e) => `${e.page} ${e.edit.block} ${e.edit.text ?? e.edit.do}`));
    return { kept: true };
  }, (now) => { a.shown = now; }, () => 1);
  a.mode = "behind";
  s.push("p", { do: "split", block: "1", new: "n" });
  s.push("q", text("9", "z"));
  await s.flush();
  assert.deepEqual(kept, [["p 1 split", "q 9 z"]]);
  assert.ok(s.pending() && !s.holds(), "a lock takes nothing with it");
  assert.match(unsaved(a.shown), /kept on this device/);
  assert.doesNotMatch(unsaved(a.shown), /it is gone/);
  // one more, not told yet, then one the disk refuses: only in the window
  s.push("p", text("n", "a"), undefined, "");
  assert.ok(s.holds());
  room = false;
  await s.flush();
  assert.ok(s.holds());
  assert.match(unsaved(a.shown), /kept in this window/);
  room = true;
  await s.flush();
  assert.deepEqual(kept.at(-1), ["p 1 split", "q 9 z", "p n a"]);
  a.mode = "ok";
  await s.flush();
  assert.ok(!s.pending() && !s.holds());
  assert.equal(unsaved(a.shown), "");
});

test("a full disk: the app has the edits, only writing is asked for again", async () => {
  const a = app();
  a.mode = "full";
  a.s.push("p", { do: "split", block: "1", new: "n" });
  a.s.push("q", text("2", "x"));
  a.s.push("p", text("n", "y"));
  await a.s.flush();
  assert.equal(a.took.length, 3);
  assert.match(unsaved(a.shown), /Free some space/);
  await a.tick();
  a.mode = "ok";
  await a.tick();
  assert.equal(a.took.length, 3);
  assert.deepEqual(a.asked, [1, 1, 1, 0, 0]);
  assert.deepEqual([a.s.pending(), unsaved(a.shown), a.timers.length], [false, "", 0]);
});

test("one that can never be taken is set aside with its text, the others go", async () => {
  const a = app();
  a.never.add("2");
  for (const b of ["1", "2", "3"]) a.s.push("p", text(b, `t${b}`), undefined, "");
  await a.s.flush();
  assert.deepEqual(a.took, ["p set_text 1 t1", "p set_text 3 t3"]);
  assert.deepEqual(a.shown.aside, [{ block: "2", text: "t2", why: "no such block" }]);
  a.s.push("p", text("2", "t2 and more"), undefined, "t2");
  await a.s.flush();
  assert.deepEqual(a.shown.aside.map((x) => x.text), ["t2 and more"]);
  a.s.drop();
  assert.deepEqual([a.shown.aside, a.s.pending()], [[], false]);
});

test("a text that was refused stays shown until its words are taken, copied or locked away", async () => {
  const a = app();
  const refused = async (t, was) => { a.never.add("1"); a.s.push("p", text("1", t), 1, was); await a.s.flush(); a.never.clear(); };
  const taken = async (t, was) => { a.s.push("p", text("1", t), 2, was); await a.s.flush(); };
  const shown = () => a.shown.aside.map((x) => x.text);
  await refused("one two", "one");
  // the page was drawn again without it, and the person types there
  await taken("one.", "one");
  assert.deepEqual(shown(), ["one two"]);
  await refused("one. three", "one.");
  assert.deepEqual(shown(), ["one two", "one. three"]);
  // typed on: one text, the longer
  await refused("one. three four", "one. three");
  assert.deepEqual(shown(), ["one two", "one. three four"]);
  await taken("one. three four!", "one. three four");
  assert.deepEqual(shown(), ["one two"]);
  a.s.drop();
  assert.deepEqual(shown(), []);
});

test("what is typed while a command is under way is not changed in it", async () => {
  const a = app();
  a.s.push("p", text("1", "a"));
  const under = a.s.flush();
  a.s.push("p", text("1", "ab"));
  await under;
  assert.deepEqual(a.took, ["p set_text 1 a", "p set_text 1 ab"]);
});

test("a lock empties it", async () => {
  const a = app();
  a.mode = "behind";
  a.s.push("p", text("1", "a"));
  await a.s.flush();
  a.mode = "locked";
  await a.tick();
  a.mode = "ok";
  await a.tick();
  assert.deepEqual([a.took, a.s.pending(), a.timers.length], [[], false, 0]);
});

test("typed on two drawings of the page: two commands, each naming its own", async () => {
  const sent = [];
  let taken = false;
  const s = sender(async (c) => { if (!taken) return { wait: "x" }; sent.push([c.on, c.edits.map((e) => e.text)]); return { done: c.edits.length }; }, () => {}, () => 1);
  s.push("p", text("1", "a"), 1, "");
  s.push("p", text("1", "ab"), 1, "a");
  s.push("p", text("1", "abc"), 2, "ab");
  await s.flush();
  assert.deepEqual(s.pages(), ["p"]);
  taken = true;
  await s.flush();
  assert.deepEqual(sent, [[1, ["ab"]], [2, ["abc"]]]);
});

test("a page is named as waiting until its edit is answered, also while that is on its way", async () => {
  let answer;
  const s = sender(() => new Promise((r) => { answer = r; }), () => {}, () => 1);
  s.push("p", text("1", "a"), 1);
  const done = s.flush();
  await null;
  assert.deepEqual([s.pages(), s.waits("p")], [["p"], true]);
  answer({ done: 1 });
  await done;
  assert.deepEqual([s.pages(), s.waits("p")], [[], false]);
});

// what the app makes of an edit: the one stretch in which the texts differ
const stretch = (was, now) => { const { from, to, by } = change(was, now); return [now.slice(from, to + by), to - from]; };
for (const [what, texts, sent] of [
  ["typing on", ["abXcd", "abXYcd", "abXYZcd"], ["abXYZcd"]],
  ["typing, then taking back", ["abXcd", "abXYcd", "abXcd"], ["abXcd"]],
  ["deleting on, and typing there", ["abc", "ab", "abX"], ["abX"]],
  ["at another place in the line", ["aXbcd", "aXbcdY", "aXbcdYZ"], ["aXbcd", "aXbcdYZ"]],
  ["and back at the first", ["aXbcd", "aXbcdY", "aXWbcdY"], ["aXbcd", "aXbcdY", "aXWbcdY"]],
]) test(`typed while nothing is taken: ${what}`, async () => {
  let taken = false;
  const got = [];
  const s = sender(async (c) => { if (!taken) return { wait: "x" }; got.push(...c.edits.map((e) => e.text)); return { done: c.edits.length }; }, () => {}, () => 1);
  let was = "abcd";
  for (const t of texts) { s.push("p", text("1", t), 1, was); was = t; await s.flush(); }
  taken = true;
  await s.flush();
  assert.deepEqual(got, sent);
  // no edit writes anew what the person did not touch
  got.reduce((a, b) => { const [ins, del] = stretch(a, b); assert.ok(ins.length + del <= 4, `${a} to ${b}`); return b; }, "abcd");
});

test("the line names what is so", () => {
  const none = { waiting: 0, unwritten: false, why: "" };
  assert.equal(unsaved(none, null), "");
  assert.equal(unsaved(none, "Because"), "This device cannot change pages now. Because.");
  assert.match(unsaved({ ...none, waiting: 1, why: "Busy" }, null), /^Not saved: this device cannot change pages now\. Busy\. What you type is kept/);
});

test("a refusal without text does not take a set-aside text away", async () => {
  const a = app();
  a.never.add("2");
  a.s.push("p", text("2", "mine"));
  a.s.push("p", { do: "split", block: "2", new: "n" });
  await a.s.flush();
  assert.deepEqual(a.shown.aside.map((x) => x.text), ["mine", ""]);
});

test("a lock while a command is under way: its answer brings nothing back", async () => {
  let answer;
  const shown = [];
  const s = sender(() => new Promise((ok) => { answer = ok; }), (x) => shown.push(x), () => 1);
  s.push("p", text("1", "secret"));
  const under = s.flush();
  s.empty();
  answer({ done: 0, why: "no such block" });
  await under;
  assert.equal(s.pending(), false);
  assert.ok(!JSON.stringify(shown).includes("secret"));
});

test("what no page took is held until the person takes it, or a lock", async () => {
  for (const end of ["drop", "empty"]) {
    const a = app();
    a.never.add("1");
    assert.equal(a.s.holds(), false);
    a.s.push("p", text("1", "words"), undefined, "");
    await a.s.flush();
    assert.deepEqual([a.s.pending(), a.s.holds(), a.shown.aside.length], [false, true, 1]);
    a.s[end]();
    assert.equal(a.s.holds(), false);
  }
});

test("a lock lets go of an answer that never came, or comes late", async () => {
  const sent = [], answers = [];
  const s = sender((c) => { sent.push(c.edits.map((e) => e.text)); return new Promise((ok) => answers.push(() => ok({ done: c.edits.length }))); }, () => {}, () => 1);
  s.push("p", text("1", "a"), 1, "");
  s.flush();
  s.empty();
  s.push("p", text("1", "b"), 2, "");
  const after = s.flush();
  assert.deepEqual(sent, [["a"], ["b"]]);
  // the old answer now: nothing is sent twice, and what is under way is not changed
  answers[0]();
  await new Promise((ok) => setImmediate(ok));
  s.push("p", text("1", "bc"), 2, "b");
  assert.deepEqual([sent, s.pending()], [[["a"], ["b"]], true]);
  answers[1]();
  await new Promise((ok) => setImmediate(ok));
  answers[2]();
  await after;
  assert.deepEqual([sent, s.pending()], [[["a"], ["b"], ["bc"]], false]);
});

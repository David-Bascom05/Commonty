// The Photos editor (app/web/screens/photos/editor.js) on a stand-in for the
// page: what Close asks, and what a step back takes back
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test, { mock } from "node:test";
import * as frame from "../../app/web/screens/photos/frame.js";
import * as crop from "../../app/web/screens/photos/crop.js";
import * as steps from "../../app/web/screens/photos/steps.js";

globalThis.cancelAnimationFrame = () => {};

class Node {
  constructor(tag, props = {}, children = []) {
    this.tag = tag; this.on = {}; this.children = children.filter(Boolean); this.style = { setProperty() {} }; this.dataset = {};
    const has = new Set();
    this.classList = { add: (c) => has.add(c), remove: (c) => has.delete(c), contains: (c) => has.has(c), toggle: (c, on = !has.has(c)) => (on ? has.add(c) : has.delete(c)) };
    Object.assign(this, props);
  }
  get childNodes() { return this.children; }
  get firstChild() { return this.children[0]; }
  addEventListener(type, f) { (this.on[type] ??= []).push(f); }
  removeEventListener(type, f) { this.on[type] = (this.on[type] ?? []).filter((x) => x !== f); }
  fire(type, e = {}) { for (const f of [...(this.on[type] ?? [])]) f({ type, target: this, preventDefault() {}, ...e }); }
  replaceChildren(...c) { this.children = c.filter(Boolean); }
  append(...c) { this.children.push(...c); }
  remove() {}
  closest() { return null; }
  setPointerCapture() {}
  getBoundingClientRect() { return { left: 0, top: 0, right: 900, bottom: 600, width: 900, height: 600 }; }
  getContext() { return { setTransform() {}, clearRect() {} }; }
  // everything under it, deepest last
  all() { return [this, ...this.children.flatMap((c) => c.all?.() ?? [])]; }
}
const el = (tag, props, ...children) => new Node(tag, props, children);
globalThis.window = globalThis;
globalThis.devicePixelRatio = 1;
globalThis.ResizeObserver = class { observe() {} disconnect() {} };
globalThis.document = new Node("document");
document.querySelector = () => null; // no popup is up
globalThis.structuredClone ??= (v) => JSON.parse(JSON.stringify(v));

const said = [], went = [], failed = [];
let question = null, refuse = false, slow = null, there = null, kept = null, told = [];
globalThis.page = {
  pen: (canvas) => canvas.getContext("2d"),
  ...frame, ...crop, ...steps, el,
  invoke: async (name, { action, ...rest }) => {
    said.push(action ?? { [name]: rest });
    if (action?.do === "details") return { width: 400, height: 300 };
    if (action?.do === "edits") return { edits: null, made: null, of: "first", ...kept }; // a copy, changed again, when not said
    if (action?.do === "copy") { if (slow) await new Promise((done) => slow.push(done)); if (refuse) throw new Error("no"); return { id: "b", edit: 7 }; }
    if (action?.do === "edit" && slow) await new Promise((done) => slow.push(done));
    if (action?.do === "edit" && refuse) throw new Error("no");
    if (action?.do === "edit" && there) {
      // as Photos::edit_over answers
      const has = (list, r) => list.some((x) => JSON.stringify(x) === JSON.stringify(r));
      const unseen = [there.edits, ...(there.apart ?? [])].filter((r) => r && !has([...action.seen, action.over, action.recipe], r));
      if (unseen.length || !has([action.over, action.recipe], there.edits)) return { changed: true, there: there.edits, unseen };
    }
    return {};
  },
  // as app.js: a screen with something not saved is asked first
  go: (name, params) => { if (page.photoEdit.asks?.(() => page.go(name, params))) return; went.push(name); page.at = params; },
  menu: (button, items, { onclose }) => { page.choices = items; page.close = onclose; },
  fail(e) { failed.push(e); }, toast(text) { told.push(text); }, ready: async () => {}, screenUrl: (id) => id, noted() {}, decoded: async () => Object.assign(el("img"), { naturalWidth: 400, naturalHeight: 300 }),
  deepUrl() {}, forgetMonths() {}, nowIn() {}, hiddenView: () => false, leftHidden() {}, tell() {}, hold() {},
  iconButton: (label, icon, onclick) => el("button", { label, onclick }),
  popup: ({ title, foot, onclose }) => (question = { title, foot, close: () => { question = null; onclose(); } }),
  look: () => ({ view: { s: 1, x: 0, y: 0 }, pic: { w: 400, h: 300 }, original: { w: 400, h: 300 }, box: () => ({ w: 900, h: 600 }), resize() {}, show() {}, fit() {}, by() {} }),
  fitted: () => ({ w: 400, h: 300 }), deep() {},
  TABS: [{ name: "Crop" }, { name: "Adjust" }, { name: "Filters" }, { name: "Markup" }, { name: "Test", open: (ed) => (page.ed = ed, { tools: () => [el("div", { className: "test-tools" })], let: () => page.lets++, leave: () => page.gone++ }) }],
  lets: 0, gone: 0, lookUrl: (id, n) => `${id}/${n}`, looked: (ask, show) => ({ want: (tools) => { page.wanted = tools; }, on: false, leave() {}, ask, show }),
  filters: () => [el("div")], lookOf: () => "none",
  cropper: () => ({ cut: el("div"), tools: el("div"), swap: el("button"), show() {}, by() {}, let() {}, forget() {} }),
  corrector: () => ({ button: el("button"), tools: el("div"), open: false, show() {}, draw() {}, auto() {}, close() {}, let() {}, rest: () => null }),
  markup: (ed) => ({ get whole() { return ed.recipe; }, tools: el("div"), picks: [], idle: () => true, key: () => false, let() {}, leave() {}, draw() {}, blurs() {}, drop() {}, typed: () => false }),
};
// both layouts as they are, and a window that is made narrow
const swaps = new Set();
page.phonePages = { matches: false, addEventListener: (_, f) => swaps.add(f), removeEventListener: (_, f) => swaps.delete(f) };
for (const name of ["editordesk", "editorphone"]) {
  const code = readFileSync(new URL(`../../app/web/screens/photos/${name}.js`, import.meta.url), "utf8").replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;");
  Object.assign(page, await import(`data:text/javascript,${encodeURIComponent(code)}`));
}
const code = readFileSync(new URL("../../app/web/screens/photos/editor.js", import.meta.url), "utf8")
  .replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;").replaceAll('import("../../kit/menu.js")', "Promise.resolve(globalThis.page)");
assert.ok(!/^import /m.test(code));
const { photoEdit } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
page.photoEdit = photoEdit;
const settled = async () => { for (let i = 0; i < 50; i++) await Promise.resolve(); };
async function opened(more = {}) {
  said.length = went.length = failed.length = 0;
  question = null; refuse = false;
  const screen = photoEdit.render({ id: "a", view: "timeline", month: "2026-12", ...more });
  await settled();
  assert.deepEqual(failed, []);
  const press = async (label) => { screen.all().find((n) => n.label === label).onclick(); await settled(); };
  const answer = async (label) => { question.foot.find((n) => n.label === label).onclick(); await settled(); };
  const dial = () => screen.all().find((n) => n.className === "ph-dial");
  const key = (k, more = {}) => document.fire("keydown", { key: k, ...more, target: screen });
  return { screen, press, answer, dial, key, edits: () => said.filter((a) => a.do === "edit") };
}

test("Cancel asks before unsaved work goes: Save, Discard or Keep editing", async () => {
  let e = await opened();
  await e.press("Cancel");
  assert.deepEqual([question, went], [null, ["photo"]], "nothing done, nothing asked");
  photoEdit.leave();

  e = await opened();
  await e.press("Turn right");
  await e.press("Cancel");
  assert.deepEqual([question?.title, went], ["Save this photo's edits?", []], "closed without a word");
  await e.answer("Keep editing");
  assert.deepEqual([question, went, e.edits()], [null, [], []]);
  // a save that fails keeps the editor and what was done
  refuse = true;
  await e.press("Cancel");
  await e.answer("Save");
  assert.deepEqual([went, e.edits().length], [[], 1]);
  refuse = false;
  await e.press("Cancel");
  await e.answer("Save");
  assert.deepEqual([went, e.edits()[1].recipe.turns], [["photo"], 1]);
  photoEdit.leave();

  e = await opened();
  await e.press("Turn left");
  await e.press("Cancel");
  await e.answer("Discard");
  assert.deepEqual([went, e.edits()], [["photo"], []]);
  photoEdit.leave();
  assert.equal(photoEdit.holds(), false);
});

test("Ctrl+Z right after a key on the dial takes that turn back, and it can be done again", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  const e = await opened();
  const at = () => Number(e.dial().ariaValueNow);
  e.dial().fire("keydown", { key: "PageUp" });
  assert.equal(at(), 5);
  e.key("z", { ctrlKey: true });
  assert.equal(at(), 0, "the turn stayed");
  mock.timers.tick(1000);
  assert.equal(at(), 0);
  e.key("z", { ctrlKey: true, shiftKey: true });
  assert.equal(at(), 5, "and is not lost");
  photoEdit.leave();
  mock.timers.reset();
});

test("Escape and a phone's back arrow leave as Cancel does: at once, or with its question", async () => {
  assert.equal(photoEdit.sub, true, "the arrow is in a phone's header");
  for (const out of [(e) => e.key("Escape"), () => assert.equal(photoEdit.back(), true)]) {
    let e = await opened();
    out(e);
    await settled();
    assert.deepEqual([question, went], [null, ["photo"]]);
    photoEdit.leave();
    e = await opened();
    await e.press("Turn right");
    out(e);
    await settled();
    assert.deepEqual([question?.title, went, e.edits()], ["Save this photo's edits?", [], []]);
    // the question's own Escape is Keep editing, and asks nothing again
    e.key("Escape", { defaultPrevented: true });
    await e.answer("Discard");
    assert.deepEqual([went, e.edits()], [["photo"], []]);
    photoEdit.leave();
  }
});

test("Save sends one edit and nothing else, Cancel none, and Reset none until it is saved", async () => {
  let e = await opened();
  const changes = () => said.map((a) => a.do).filter((d) => !["details", "edits", "deep", "draft"].includes(d));
  await e.press("Turn right");
  await e.press("Reset");
  assert.deepEqual(changes(), []);
  await e.press("Undo");
  await e.press("Cancel");
  await e.answer("Discard");
  assert.deepEqual(changes(), []);
  photoEdit.leave();
  kept = { edits: { ...page.plain(), turns: 1 } };
  e = await opened();
  await e.press("Reset");
  await e.press("Save");
  assert.deepEqual([changes(), e.edits()[0].recipe], [["edit"], null], "the recipe goes, by the same one call");
  photoEdit.leave();
  kept = null;
});

test("marks outside the crop are saved where they were drawn", async () => {
  const markup = [{ kind: "rect", rect: { x: 1.5, y: 0.2, w: 0.4, h: 0.3 }, color: "#ff0000", width: 0.01 }, { kind: "blur", rect: { x: -0.8, y: 0.2, w: 0.5, h: 0.3 }, size: 0.02 }];
  kept = { edits: { ...page.plain(), crop: { x: 0.4, y: 0.4, w: 0.25, h: 0.25 }, markup } };
  const e = await opened();
  await e.key("ArrowRight");
  await e.press("Mirror");
  await e.press("Mirror");
  await e.press("Turn right");
  await e.press("Save");
  const sent = e.edits()[0].recipe.markup;
  assert.ok(sent[0].rect.w > 0.2 && [sent[0].rect.x, sent[0].rect.y].some((v) => v > 1 || v < 0), JSON.stringify(sent));
  assert.ok(sent[1].rect.w > 0.2 && sent[1].rect.h > 0.2, "a blur keeps its size");
  photoEdit.leave();
  kept = null;
});

test("edits an older version saved over are one Undo away, and it is said", async () => {
  const [mine, theirs] = [{ ...page.plain(), turns: 1, markup: [{ kind: "pen", points: [{ x: 0.5, y: 0.5 }], color: "#ff0000", width: 0.01, highlighter: false, opacity: 0.3 }] }, { ...page.plain(), flip: true }];
  for (const edits of [theirs, null]) {
    kept = { edits, made: mine }; told = [];
    const e = await opened();
    assert.deepEqual([photoEdit.holds(), told.length], [false, 1], "opened on what is saved, and said");
    await e.press("Undo");
    await e.press("Save");
    assert.deepEqual(e.edits()[0].recipe, mine);
    photoEdit.leave();
  }
  kept = null; told = [];
  await opened();
  assert.deepEqual(told, []);
  photoEdit.leave();
});

test("what is not saved is kept as a draft half a second after it, and comes back", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const drafts = () => said.filter((a) => a.do === "draft").map((a) => a.recipe?.turns ?? null);
  const rest = async () => { t.mock.timers.tick(500); await settled(); };
  let e = await opened();
  await rest();
  assert.deepEqual(drafts(), [], "nothing done, nothing kept");
  await e.press("Turn right");
  await e.press("Turn right");
  assert.deepEqual(drafts(), []);
  await rest();
  assert.deepEqual([drafts(), said.find((a) => a.do === "draft").over], [[2], null]);
  // the app locks by itself before the next half second is over
  await e.press("Turn right");
  photoEdit.leave();
  await settled();
  assert.deepEqual(drafts(), [2, 3]);

  const mine = { ...page.plain(), turns: 3 };
  kept = { draft: { recipe: mine, over: null } }; told = [];
  e = await opened();
  assert.deepEqual([photoEdit.holds(), told.length], [true, 1]);
  await rest();
  assert.deepEqual(drafts(), [], "kept already");
  await e.press("Save");
  await rest();
  assert.deepEqual([e.edits()[0].recipe, drafts()], [mine, []], "the save ends it");
  photoEdit.leave();

  e = await opened();
  await e.press("Undo");
  await rest();
  assert.deepEqual([photoEdit.holds(), drafts()], [false, [null]]);
  photoEdit.leave();

  // saved elsewhere since: that is shown, the draft is one Redo away and stays kept
  kept = { edits: { ...page.plain(), flip: true }, draft: { recipe: mine, over: null } };
  e = await opened();
  await rest();
  assert.deepEqual([photoEdit.holds(), drafts()], [false, []]);
  await e.press("Redo");
  await e.press("Save");
  assert.deepEqual(e.edits()[0].recipe, mine);
  photoEdit.leave();
  kept = null;
});

test("edits another device saved meanwhile are asked about, and neither is lost", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const theirs = { ...page.plain(), flip: true };
  there = { edits: theirs };
  let e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  assert.deepEqual([question?.title, went], ["Another device edited this photo", []]);
  // closing the question saves nothing
  question.close();
  await settled();
  assert.deepEqual([photoEdit.holds(), e.edits().length, went], [true, 1, []]);
  await e.press("Save");
  await e.answer("Use mine");
  assert.deepEqual([e.edits().at(-1).recipe.turns, e.edits().at(-1).over, e.edits().at(-1).instead, went], [1, theirs, [theirs], ["photo"]]);
  photoEdit.leave();

  e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.answer("Keep theirs");
  t.mock.timers.tick(500);
  await settled();
  assert.deepEqual([photoEdit.holds(), went], [false, []]);
  assert.deepEqual(said.filter((a) => a.do === "draft").map((a) => a.recipe?.turns), [1], "mine stay kept");
  await e.press("Undo");
  assert.equal(photoEdit.holds(), true);
  await e.press("Save");
  assert.deepEqual([e.edits().at(-1).recipe.turns, e.edits().at(-1).over, went], [1, theirs, ["photo"]]);
  photoEdit.leave();
  there = null;

  // and on the next opening the other's are a step back
  kept = { edits: { ...page.plain(), turns: 1 }, apart: [theirs] }; told = [];
  e = await opened();
  assert.deepEqual([photoEdit.holds(), told.length], [false, 1]);
  await e.press("Undo");
  await e.press("Save");
  assert.deepEqual(e.edits()[0].recipe, theirs);
  photoEdit.leave();
  kept = null;
});

test("what is changed while a save runs is kept at once, and is what the next Save sends", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] }); // and no time passes: what is not kept at once is not kept
  const drafts = () => said.filter((a) => a.do === "draft").map((a) => [a.recipe?.turns ?? null, a.over?.turns ?? null]);
  const through = async () => { slow.shift()(); await settled(); };
  // the app locks or stops with the save not answered yet
  slow = [];
  let e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.press("Turn right");
  await e.press("Turn right");
  assert.deepEqual(drafts(), [[1, null], [2, 1], [3, 1]], "each at once, over what is being saved");
  photoEdit.leave();
  await through();
  t.mock.timers.tick(1000);
  await settled();
  assert.deepEqual([drafts().length, went], [3, []], "nothing kept or taken away after it, and no other screen opened");

  // taken back while it is being saved: that is the newest
  e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.press("Undo");
  assert.deepEqual(drafts(), [[1, null], [0, 1]]);
  await e.press("Redo");
  assert.deepEqual(drafts().at(-1), [1, null], "and the save's own again");
  await through();
  assert.deepEqual([photoEdit.holds(), went], [false, ["photo"]]);
  photoEdit.leave();

  // and before a lock or a quit, a change of this moment is with the app
  slow = null;
  e = await opened();
  await e.press("Turn right");
  await photoEdit.flush();
  assert.deepEqual(drafts(), [[1, null]]);
  photoEdit.leave();
  await photoEdit.flush();
  slow = [];

  // saved, with more done meanwhile: the editor stays and asks nothing, and
  // Save pressed again saves the newest
  e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.press("Turn right");
  await through();
  assert.deepEqual([question, went, photoEdit.holds(), drafts().at(-1)], [null, [], true, [2, 1]]);
  await e.press("Save");
  await e.press("Turn right");
  await e.press("Save");
  await through();
  await through();
  assert.deepEqual([e.edits().map((a) => [a.recipe.turns, a.over?.turns ?? null]), went], [[[1, null], [2, 1], [3, 2]], ["photo"]]);
  photoEdit.leave();

  // leaving with Save while an older save runs saves the newest first
  e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.press("Turn right");
  await e.press("Cancel");
  await e.answer("Save");
  await through();
  assert.deepEqual(went, []);
  await through();
  assert.deepEqual([e.edits().map((a) => a.recipe.turns), went], [[1, 2], ["photo"]]);
  photoEdit.leave();

  // leaving while it is saved, with nothing more done, or with that thrown
  // away: no question about what is being saved, and no draft of older edits
  e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.press("Turn right");
  await e.press("Cancel");
  await e.answer("Discard");
  assert.deepEqual([went, drafts().at(-1), photoEdit.holds()], [["photo"], [1, null], false]);
  photoEdit.leave();
  await through();
  assert.deepEqual([drafts().at(-1), e.edits().length], [[1, null], 1]);

  // a save that fails: the newest is still there and still kept
  e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.press("Turn right");
  refuse = true;
  await through();
  t.mock.timers.tick(500);
  await settled();
  assert.deepEqual([photoEdit.holds(), drafts().at(-1)], [true, [2, null]]);
  photoEdit.leave();
  slow = null;
});

test("leaving with Save ends when the app locks before the save on its way does", async () => {
  slow = [];
  const e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  await e.press("Turn right");
  let ahead = "still asked";
  photoEdit.settle().then((a) => { ahead = a; });
  await settled();
  await e.answer("Save");
  photoEdit.leave();
  slow.shift()();
  await settled();
  // (what loops for good would hang this process too: with nothing unsaved it ends)
  const was = ahead;
  await e.press("Undo");
  slow = null;
  assert.equal(was, false, "it answers, and nothing goes on from a screen that is gone");
  assert.deepEqual([e.edits().length, went], [1, []]);
  assert.deepEqual(said.filter((a) => a.do === "draft").at(-1).recipe.turns, 2, "the newest is the draft");
});

test("a change is in the draft before its save is asked for, and drafts that do not read are said", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let e = await opened();
  await e.press("Turn right");
  refuse = true;
  await e.press("Save"); // within the half second
  assert.deepEqual(said.filter((a) => ["draft", "edit"].includes(a.do)).map((a) => [a.do, a.recipe.turns]), [["draft", 1], ["edit", 1]]);
  photoEdit.leave();
  kept = { unread: "drafts cannot be read now" };
  said.length = failed.length = 0;
  refuse = false;
  photoEdit.render({ id: "a", view: "timeline", month: "2026-12" });
  await settled();
  assert.deepEqual([failed, photoEdit.holds()], [["drafts cannot be read now"], false], "opens all the same");
  photoEdit.leave();
  kept = null;
});

test("a change saved within half a second is a draft before the question about the other device is asked", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  there = { edits: { ...page.plain(), flip: true } };
  const e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  assert.equal(question?.title, "Another device edited this photo");
  // locked or ended here, with no answer
  assert.deepEqual(said.filter((a) => a.do === "draft").map((a) => [a.recipe.turns, a.over]), [[1, null]]);
  photoEdit.leave();
  await settled();
  assert.deepEqual(said.filter((a) => a.do === "draft").length, 1, "and it is not taken away");
  there = null;
});

test("another device's edits that lie beside the stored ones are asked about too", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const [one, two] = [{ ...page.plain(), flip: true }, { ...page.plain(), turns: 3 }];
  const mine = { ...page.plain(), turns: 1 };
  // saved here before; the other device's came after the editor opened, and
  // the one stored is still the one it opened on
  const open = async () => { kept = { edits: mine }; there = null; const e = await opened(); there = { edits: mine, apart: [one] }; await e.press("Turn right"); await e.press("Save"); return e; };
  let e = await open();
  assert.equal(question?.title, "Another device edited this photo");
  // a second one arrives while the question is open
  there.apart.push(two);
  await e.answer("Use mine");
  assert.equal(question?.title, "Another device edited this photo", "asked again");
  await e.answer("Use mine");
  assert.deepEqual([e.edits().at(-1).recipe.turns, e.edits().at(-1).over, e.edits().at(-1).instead, went], [2, mine, [one, two], ["photo"]]);
  photoEdit.leave();

  e = await open();
  await e.answer("Keep theirs");
  assert.deepEqual([e.edits().at(-1).recipe, e.edits().at(-1).instead, photoEdit.holds(), went], [one, [mine], false, []], "theirs is saved, mine lies beside");
  t.mock.timers.tick(500);
  await settled();
  assert.equal(said.filter((a) => a.do === "draft").at(-1).recipe?.turns, 2, "what was not saved stays kept");
  await e.press("Undo");
  assert.equal(photoEdit.holds(), true);
  photoEdit.leave();

  // two at once: the one not taken is a step back, before one's own
  kept = { edits: mine }; there = null;
  e = await opened();
  there = { edits: one, apart: [two] };
  await e.press("Turn right");
  await e.press("Save");
  await e.answer("Keep theirs");
  await e.press("Undo");
  await e.press("Save");
  assert.equal(e.edits().at(-1).recipe.turns, 3);
  photoEdit.leave();
  kept = there = null;
});

test("a tab of its own file sets a tool of the edit, a step like any other", async () => {
  const e = await opened();
  const { ed } = page;
  page.lets = page.gone = 0;
  const strip = () => e.screen.all().some((n) => n.className === "test-tools");
  assert.equal(strip(), false);
  e.screen.all().find((n) => n.tag === "c-tabs").onchange({ detail: "Test" });
  assert.ok(strip(), "its tools are in the strip");
  ed.use("exposure", { amount: 0.5 });
  assert.deepEqual([ed.tool("exposure"), page.wanted], [{ v: 1, amount: 0.5 }, { tools: { exposure: { v: 1, amount: 0.5 } } }], "drawn while it moves");
  ed.done();
  ed.use("exposure", null);
  assert.equal(ed.tool("exposure"), null);
  ed.done();
  await e.press("Undo");
  assert.equal(ed.tool("exposure").amount, 0.5);
  assert.ok(page.lets > 0, "put down before a step back");
  await e.press("Save");
  assert.deepEqual(e.edits()[0].recipe.tools, { exposure: { v: 1, amount: 0.5 } });
  photoEdit.leave();
  assert.equal(page.gone, 1);
});

test("an edit is saved as a copy, into the albums picked alone; a copy is changed itself", async () => {
  const waited = () => new Promise((done) => setTimeout(done, 5));
  const copies = () => said.filter((a) => a.do === "copy");
  kept = { of: undefined };
  // in no album: Save just saves, and the copy is what is shown after
  let e = await opened();
  assert.ok(e.screen.all().find((n) => n.label === "Save as another").hidden);
  await e.press("Turn right");
  await e.press("Save");
  assert.deepEqual([copies().map((a) => [a.id, a.recipe.turns, a.albums]), e.edits(), went, page.at.id, page.at.view], [[["a", 1, []]], [], ["photo"], "b", "timeline"]);
  // in an album: asked, and closing the question saves nothing
  kept = { of: undefined, albums: [{ id: "x", name: "Trip" }, { id: "y", name: "Sea" }] };
  e = await opened();
  await e.press("Turn right");
  await e.press("Save");
  assert.deepEqual(page.choices.slice(1).map((i) => i.label), ["In all its albums", "In Trip", "In Sea", "Only in my library"]);
  page.close();
  await waited();
  assert.deepEqual([copies(), went, photoEdit.holds()], [[], [], true]);
  await e.press("Save");
  page.choices.at(-1).onpick(); page.close();
  await settled();
  assert.deepEqual([copies().map((a) => a.albums), went], [[[]], ["photo"]]);
  // a save that fails keeps what was done, and the photo as it was
  e = await opened();
  await e.press("Turn right");
  refuse = true;
  await e.press("Save");
  page.choices[1].onpick();
  await settled();
  assert.deepEqual([copies().map((a) => a.albums), went, photoEdit.holds(), failed.length], [[["x", "y"]], [], true, 1]);
  // what is done while the copy is made is the copy's
  kept = { of: undefined };
  e = await opened();
  await e.press("Turn right");
  slow = [];
  e.press("Save");
  await settled();
  await e.press("Turn right");
  const going = slow; slow = null;
  going.forEach((f) => f());
  await settled();
  assert.deepEqual([went, photoEdit.holds()], [[], true]);
  assert.deepEqual(said.filter((a) => a.do === "draft").slice(-2).map((a) => [a.id, a.recipe?.turns ?? null]), [["a", null], ["b", 2]]);
  await e.press("Save");
  assert.deepEqual([e.edits().map((a) => [a.id, a.recipe.turns, a.over.turns]), copies().length], [[["b", 2, 1]], 1]);
  // one more of a copy, which stays as it was saved
  kept = { edits: { turns: 1 } };
  e = await opened();
  await e.press("Save as another");
  assert.deepEqual([copies().map((a) => [a.id, a.recipe.turns]), e.edits(), page.at.id], [[["a", 1]], [], "b"]);
  // a copy in an album is asked about as the first time, and stays there as it is
  kept = { edits: { turns: 1 }, albums: [{ id: "x", name: "Trip" }] };
  for (const [pick, albums] of [[1, ["x"]], [-1, []]]) {
    e = await opened();
    await e.press("Turn right");
    await e.press("Save");
    assert.deepEqual(page.choices.slice(1).map((i) => i.label), ["In Trip", "Only in my library"]);
    page.choices.at(pick).onpick(); page.close();
    await settled();
    assert.deepEqual([copies().map((a) => [a.id, a.recipe.turns, a.albums]), e.edits(), page.at.id], [[["a", 2, albums]], [], "b"]);
  }
  // its edits gone there is nothing to save, and it keeps them
  e = await opened();
  await e.press("Reset");
  assert.deepEqual([photoEdit.holds(), e.screen.all().find((n) => n.label === "Save").disabled], [false, true]);
  // in none it is changed itself, and nothing is asked
  kept = { edits: { turns: 1 }, albums: [] };
  e = await opened();
  page.choices = null;
  await e.press("Turn right");
  await e.press("Save");
  assert.deepEqual([copies(), e.edits().map((a) => [a.id, a.recipe.turns]), page.choices], [[], [["a", 2]], null]);
  kept = null;
});

test("held, the photo is as it was taken; let go, as it is edited, and no step is made of it", async () => {
  const e = await opened();
  const compare = e.screen.all().find((n) => n.label === "Hold to compare");
  e.screen.all().find((n) => n.tag === "c-tabs").onchange({ detail: "Test" });
  page.ed.paint();
  assert.ok(compare.hidden, "nothing to compare");
  page.ed.use("exposure", { amount: 0.5 });
  page.ed.done();
  assert.ok(!compare.hidden);
  compare.fire("pointerdown", { button: 0, stopPropagation() {} });
  assert.deepEqual([page.wanted, compare.ariaPressed], [null, "true"]);
  compare.fire("lostpointercapture");
  assert.deepEqual([page.wanted, compare.ariaPressed], [{ tools: { exposure: { v: 1, amount: 0.5 } } }, "false"]);
  compare.fire("keydown", { key: " ", stopPropagation() {} });
  assert.equal(page.wanted, null);
  compare.fire("blur");
  await e.press("Undo");
  assert.ok(Object.keys(page.wanted).length === 0 && compare.hidden, "one step");
  photoEdit.leave();
});

test("a recipe handed to the editor goes back to who handed it, and the photo's own is not touched", async () => {
  // (the editors of the tests before this one have kept their drafts)
  await new Promise((d) => setTimeout(d, 600));
  const given = [];
  const handed = { recipe: { turns: 1, made: "elsewhere" }, give: (r) => given.push(r), back: () => page.go("collage") };
  const own = () => said.filter((a) => ["edit", "copy", "draft", "edits"].includes(a.do));
  kept = { edits: { turns: 3 } };
  let e = await opened({ handed });
  assert.ok(!photoEdit.holds(), "nothing done yet");
  await e.press("Turn right");
  assert.ok(photoEdit.holds());
  // a lock: it is with who handed it
  await photoEdit.flush();
  assert.deepEqual(given.map((r) => [r.turns, r.made]), [[2, "elsewhere"]]);
  // and the lock waits until it is kept there
  let keep, locked = false;
  const give = handed.give;
  handed.give = () => new Promise((done) => { keep = done; });
  const lock = photoEdit.flush().then(() => { locked = true; });
  await settled();
  assert.equal(locked, false);
  keep();
  await lock;
  handed.give = give;
  await e.press("Turn right");
  await e.press("Done");
  assert.deepEqual([given.map((r) => r.turns), went, question], [[2, 3], ["collage"], null]);
  await new Promise((d) => setTimeout(d, 600));
  assert.deepEqual(own(), [], "no draft either");
  photoEdit.leave();
  // left without Done it asks, and Discard gives nothing
  given.length = 0;
  e = await opened({ handed: { ...handed, recipe: null } });
  await e.press("Turn right");
  await e.press("Cancel");
  assert.deepEqual([question?.title, went], ["Save this photo's edits?", []]);
  await e.answer("Discard");
  assert.deepEqual([went, given, own()], [["collage"], [], []]);
  photoEdit.leave();
  // all taken away is none
  e = await opened({ handed });
  await e.press("Reset");
  await e.press("Done");
  assert.deepEqual([given, own()], [[null], []]);
  photoEdit.leave();
  kept = null;
});

test("a phone turned, or a window made one, keeps the edit in the other layout", async () => {
  const before = swaps.size, e = await opened();
  await e.press("Turn right");
  const has = (name) => e.screen.all().some((n) => n.className === name);
  assert.ok(has("ph-ed-strip") && !has("pe-tools"));
  page.phonePages.matches = true;
  for (const f of swaps) f();
  await settled();
  assert.ok(has("pe-tools") && has("pe-bar") && !has("ph-ed-strip"));
  await e.press("Turn right");
  page.phonePages.matches = false;
  for (const f of swaps) f();
  await settled();
  assert.ok(has("ph-ed-strip") && !has("pe-tools"));
  await e.press("Save");
  assert.equal(e.edits().at(-1).recipe.turns, 2);
  photoEdit.leave();
  assert.equal(swaps.size, before, "it no longer listens");
});

test("a video opens with the tabs that take one, and is saved as a new one by its tab", async () => {
  const all = page.TABS;
  let ed = null, made = { id: "new" };
  const asked = [];
  page.TABS.push({ name: "Film", film: true, open: (e) => (ed = e, { tools: () => [el("div", { className: "film-tools" })], save: async (r) => { asked.push(r); return made; } }) });
  let e = await opened({ media: 1 });
  const tabs = e.screen.all().find((n) => n.className === "ph-ed-parts").tabs.map((t) => t.label);
  assert.deepEqual(tabs, ["Film"]);
  assert.ok(e.screen.all().some((n) => n.className === "film-tools"));
  // what the tab made of it stands there, and as it was taken again after
  const src = () => e.screen.all().find((n) => n.className === "ph-ed-src"), taken = src().firstChild ?? src().children[0];
  const drawn = el("img");
  ed.shows(drawn);
  assert.equal(src().firstChild ?? src().children[0], drawn);
  ed.shows(null);
  assert.equal(src().firstChild ?? src().children[0], taken);
  // stopped: nothing is saved and the edits stay
  const kept = made;
  made = null;
  ed.use("portrait", { smooth: 50 }, 1);
  ed.done();
  await e.press("Save");
  assert.deepEqual([went, photoEdit.holds()], [[], true]);
  made = kept;
  await e.press("Save");
  assert.deepEqual([went, page.at.id, page.at.media], [["photo"], "new", 1]);
  assert.equal(asked.at(-1).tools.portrait.smooth, 50);
  assert.ok(!said.some((a) => ["copy", "edit", "look"].includes(a.do)), "the device is asked for none of a photo's");
  assert.equal(said.filter((a) => a.do === "draft").at(-1)?.recipe ?? null, null, "no draft is left");
  photoEdit.leave();
  all.pop();
  // and a photo never has it
  e = await opened();
  assert.ok(!e.screen.all().find((n) => n.className === "ph-ed-parts").tabs.some((t) => t.label === "Film"));
  photoEdit.leave();
});

// The kit's list to pick from, and what holds it in its place, over a
// stand-in page: node --test tests/kit/pick.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { settled, type } from "./page.mjs";

const told = {};
Object.assign(globalThis, { innerWidth: 800, innerHeight: 600, requestAnimationFrame: (f) => setTimeout(f, 0) });
window.addEventListener = (name, f) => { (told[name] ??= []).push(f); };
window.removeEventListener = (name, f) => { told[name] = (told[name] ?? []).filter((x) => x !== f); };
document.getElementById = () => document.body;
const rect = (left, top) => ({ left, top, right: left + 50, bottom: top + 30, width: 50, height: 30 });
HTMLElement.prototype.getBoundingClientRect = function () { return this.rect ?? rect(0, 0); };
Object.defineProperty(HTMLElement.prototype, "style", { get() { return (this.styles ??= {}); } });
HTMLElement.prototype.setAttribute = function (k, v) { (this.attrs ??= {})[k] = v; };
const { pick } = await import("../../app/web/kit/pick.js");
const { popover } = await import("../../app/web/kit/popover.js");
const { follow } = await import("../../app/web/kit/layer.js");
const { el } = await import("../../app/web/kit/dom.js");

const button = (left, top) => { const b = el("button", {}); b.rect = rect(left, top); document.body.append(b); return b; };
const key = (p, k) => { const e = new Event("keydown", { cancelable: true }); e.key = k; p.el.querySelector(".c-picklist").dispatchEvent(e); };
const words = (p) => p.el.querySelectorAll(".words").map((w) => w.textContent);
const at = (p) => p.el.querySelector(".at")?.querySelector(".words").textContent;
const fruit = ["Apple", "Pear", "Plum"].map((label) => ({ value: label, label }));

test("typed into it narrows, and Enter picks one and closes it", () => {
  const got = [];
  const p = pick(button(10, 100), "Fruit", fruit, { current: ["Pear"], onpick: (v) => got.push(v) });
  assert.equal(document.activeElement, p.el.querySelector("input"));
  assert.equal(at(p), "Pear", "starts at the one picked now");
  type(p.el.querySelector("input"), "pl");
  assert.deepEqual(words(p), ["Apple", "Plum"]);
  key(p, "ArrowDown");
  key(p, "Enter");
  assert.deepEqual(got, ["Plum"]);
  assert.equal(p.el.isConnected, false);
});

test("one for many stays open and tells each on and off", () => {
  const got = [];
  const p = pick(button(10, 100), "Fruit", fruit, { multi: true, current: ["Plum"], onpick: (v, on) => got.push([v, on]) });
  p.el.querySelectorAll("button")[0].click();
  p.el.querySelectorAll("button")[2].click();
  assert.deepEqual(got, [["Apple", true], ["Plum", false]]);
  assert.deepEqual(p.el.querySelectorAll("button").map((b) => b.ariaSelected), ["true", "false", "false"]);
  assert.equal(p.el.isConnected, true);
  p.close();
});

test("a list on its way fills when it comes, says so when empty, and tells of a failure", async () => {
  const p = pick(button(10, 100), "Fruit", Promise.resolve(fruit), { onpick() { /* none picked */ } });
  assert.deepEqual(words(p), []);
  await settled();
  assert.deepEqual(words(p), ["Apple", "Pear", "Plum"]);
  p.close();
  const none = pick(button(10, 100), "Fruit", Promise.resolve([]), { none: "No fruit", onpick() { /* none picked */ } });
  await settled();
  assert.equal(none.el.querySelector(".said").textContent, "No fruit");
  none.close();
  let said = null;
  const bad = pick(button(10, 100), "Fruit", Promise.reject(new Error("away")), { onpick() { /* none picked */ }, onfail: (e) => { said = e.message; } });
  await settled();
  assert.equal(said, "away");
  assert.equal(bad.el.isConnected, false);
});

test("a long list draws a hundred and says how many more there are", () => {
  const p = pick(button(10, 100), "Issue", Array.from({ length: 1000 }, (_, i) => ({ value: i, label: `Issue ${i}` })), { onpick() { /* none picked */ } });
  assert.equal(words(p).length, 100);
  assert.equal(p.el.querySelector(".said").textContent, "900 more");
  type(p.el.querySelector("input"), "issue 999");
  assert.deepEqual(words(p), ["Issue 999"]);
  p.close();
});

test("what more() finds stands under the rest, and what is late is left out", async () => {
  const asked = [];
  const got = [];
  const p = pick(button(10, 100), "Fruit", fruit, { more: (q) => new Promise((done) => asked.push([q, done])), onpick: (v) => got.push(v) });
  const input = p.el.querySelector("input");
  const wait = () => new Promise((done) => setTimeout(done, 100));
  type(input, "pl");
  await wait();
  type(input, "plu");
  await wait();
  assert.deepEqual(asked.map((a) => a[0]), ["pl", "plu"]);
  asked[1][1]([{ value: 7, label: "Plug", hint: "G" }]);
  await settled();
  asked[0][1]([{ value: 8, label: "Late" }]);
  await settled();
  assert.deepEqual(words(p), ["Plum", "Plug"]);
  assert.equal(p.el.querySelector(".hint").textContent, "G");
  key(p, "ArrowDown");
  key(p, "Enter");
  assert.deepEqual(got, [7]);
});

test("held to a page drawn again, it stays open and goes with its button", async () => {
  let b = button(10, 100);
  const p = pick(follow(() => b), "Fruit", fruit, { multi: true, onpick() { /* none picked */ } });
  assert.equal(p.el.style.left, "10px");
  b.remove();
  b = button(200, 100);
  for (const f of told.pointerdown) f({ target: p.el.querySelector("button") });
  assert.equal(p.el.isConnected, true, "a press in it, its first button gone");
  for (const f of told.resize) f({ type: "resize" });
  await settled();
  assert.equal(p.el.style.left, "200px");
  b.remove();
  for (const f of told.resize) f({ type: "resize" });
  await settled();
  assert.equal(p.el.style.left, "200px", "gone from the page: where it was last seen");
  for (const f of [...told.pointerdown]) f({ target: document.body });
  assert.equal(p.el.isConnected, false, "a press elsewhere closes it");
});

test("a date field's own calendar does not close its panel", () => {
  const input = el("input", { type: "date" });
  const p = popover(button(10, 100), { title: "Due date", body: input });
  assert.equal(document.activeElement, input);
  input.matches = (q) => q.includes("input[type=date]");
  for (const f of [...told.blur]) f({});
  assert.equal(p.el.isConnected, true);
  input.matches = () => false;
  for (const f of [...told.blur]) f({});
  assert.equal(p.el.isConnected, false);
});

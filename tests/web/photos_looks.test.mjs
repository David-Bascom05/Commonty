// Filters' row of looks: its buttons come by name first, their pictures after
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

// a page of no more than the row needs; what the two files import is the page's
const el = (tag, props = {}, ...kids) => Object.assign({ tag, childNodes: kids, painted: 0, offsetLeft: 0, offsetWidth: 60, clientWidth: 400, scrollLeft: 0, classList: { toggle() {} },
  get firstChild() { return this.childNodes[0]; }, replaceChildren(...k) { this.childNodes = k; }, getContext() { return { drawImage: () => { this.painted++; } }; } }, props);
const iconButton = (ariaLabel, _, onclick, more = {}) => el("button", { ariaLabel, onclick, ...more });
Object.assign(globalThis, { el, iconButton, TABS: [], devicePixelRatio: 1, requestAnimationFrame: () => {}, createImageBitmap: async () => ({}) });
const code = ["looks.js", "filters.js"].map((f) => readFileSync(new URL(`../../app/web/screens/photos/${f}`, import.meta.url), "utf8").replace(/^import .*$/gm, "")).join("\n");
const { filters } = await import(`data:text/javascript,${encodeURIComponent(code)}`);

// Filters opened on a photo; `come()` lets the sheet of small pictures arrive
function opened(own = []) {
  const said = { own, looks: ["Film", "Mono"].map((name) => ({ name })) }, asked = [];
  let come;
  const sheet = new Promise((r) => { come = (more = {}) => r({ ...said, ...more, sheet: "" }); });
  const ed = { id: "a", recipe: { tools: {} }, tool: (n) => ed.recipe.tools[n], set() {}, done() {}, use() {}, room() {}, wrong: (e) => { throw e; } };
  const [row] = filters(ed, async (_, { action }) => { asked.push(action); return action.side ? sheet : action.ask ? new Promise(() => {}) : said; });
  return { row, asked, come };
}
const settled = () => new Promise((r) => setTimeout(r, 5));

test("a press on a look holds while its picture comes", async () => {
  const { row, asked, come } = opened();
  await settled();
  const before = [...row.childNodes], mono = before.find((b) => b.ariaLabel === "Mono");
  assert.equal(mono.firstChild.painted, 0);
  come(); await settled();
  assert.ok(before.every((b, i) => b === row.childNodes[i]) && before.length === 3, "the buttons are others");
  assert.ok(before.every((b) => b.firstChild.painted === 1), "without their pictures");
  mono.onclick();
  assert.deepEqual(asked.at(-1).ask, { look: { name: "Mono" } });
});

test("another list of looks has its own buttons", async () => {
  const { row, come } = opened();
  await settled();
  come({ own: [{ name: "Mine" }] }); await settled();
  assert.deepEqual(row.childNodes.map((b) => b.value), ["", "Mine", "Film", "Mono"]);
  assert.ok(row.childNodes.every((b) => b.firstChild.painted === 1));
});

import assert from "node:assert/strict";
import test from "node:test";
import { monty } from "../../kit/monty.js";
import { lend } from "./lent.js";

// an editor with a photo open, and the Remove tab's ways written down as they are used
function editor(finds = 2) {
  const did = [];
  let recipe = {}, steps = 0, hidden = false, busy = false;
  const tab = (textContent) => ({ textContent, getAttribute: () => "false", click: () => did.push(textContent) });
  const ed = { id: "a", get recipe() { return recipe; }, tool: (n) => recipe.tools?.[n] ?? null, stage: { parentNode: { querySelectorAll: () => ["Crop", "Adjust", "Remove"].map(tab) } },
    use(name, set, v) { const tools = { ...recipe.tools }; if (set) tools[name] = { v, ...set }; else delete tools[name]; recipe = { ...recipe, tools }; }, done() { steps++; } };
  const ways = { busy: () => busy, select: async (w) => { did.push(`select ${w}`); return finds; }, background: async (b) => { did.push(b); return true; }, sharper: async () => { did.push("sharper"); return true; } };
  const ask = async ({ recipe: r, tools }) => { const to = tools.adjust.exposure; return { recipe: { ...r, tools: { ...r.tools, exposure: { v: 1, amount: to } } } }; };
  const back = lend(ed, ways, () => hidden, ask);
  return { did, ed, back, steps: () => steps, hide: () => { hidden = true; }, work: () => { busy = true; } };
}

test("what is to be taken out is shown, and nothing goes without the person's own press", async () => {
  const e = editor();
  assert.match(await monty.does("photos.take-out", { what: "people behind" }), /2 found\. Press Remove/);
  assert.deepEqual([e.did, e.steps(), e.ed.recipe], [["Remove", "select people behind"], 0, {}]);
  e.back();
  editor(0);
  await assert.rejects(monty.does("photos.select-in", { what: "dog" }), /no “dog”/);
});

test("a step of light is set at once, in its tab, as one step", async () => {
  const e = editor();
  assert.match(await monty.does("photos.light", { how: "lighter" }), /lighter.*Undo/);
  await monty.does("photos.light", { how: "lighter" });
  await monty.does("photos.light", { how: "darker" });
  assert.equal(e.ed.tool("exposure").amount, 0.5);
  assert.deepEqual([e.did, e.steps()], [["Adjust", "Adjust", "Adjust"], 3]);
  await monty.does("photos.background", { how: "white" });
  assert.deepEqual(e.did.at(-1), { colour: "#ffffff" });
  await assert.rejects(monty.does("photos.background", { how: "https://example.com/x.jpg" }));
  e.work();
  await assert.rejects(monty.does("photos.light", { how: "lighter" }), /busy/);
  e.back();
});

test("a photo in Hidden lends him nothing, nor does an editor that is left", async () => {
  const e = editor();
  assert.equal(monty.can().length, 5);
  e.hide();
  assert.deepEqual([monty.can(), monty.ask()], [[], null]);
  await assert.rejects(monty.does("photos.light", { how: "lighter" }), /can't be done here/);
  assert.deepEqual(e.did, []);
  const f = editor();
  f.back();
  await assert.rejects(monty.does("photos.take-out", { what: "dog" }));
  assert.deepEqual([monty.can(), f.did], [[], []]);
});

test("Hidden and Trash are said by the screen that opens the photo", async () => {
  const { readFileSync } = await import("node:fs");
  const page = (f) => readFileSync(new URL(f, import.meta.url), "utf8");
  assert.match(page("editor.js"), /nowIn\(hiddenView\(p\.view\), p\.view === "trash"\);/);
  assert.match(page("photos.js"), /notMontys = \(\) => inHidden \|\| inTrash;/);
  assert.match(page("remove.js"), /}, notMontys, ask\);/);
});

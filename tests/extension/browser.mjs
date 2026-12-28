// The finder on the form set in a real browser, headless:
//   node tests/extension/browser.mjs           check every form
//   node tests/extension/browser.mjs --record  and write what the reader saw
//                                               to fields.json, which
//                                               find.test.mjs reads without a browser
// Needs Playwright and its Chromium on this computer; nothing is fetched
import { createRequire } from "node:module";
import { readFileSync, writeFileSync } from "node:fs";
import { forms } from "./forms.mjs";
const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? "playwright");

const here = (p) => new URL(p, import.meta.url);
const source = ["find.js", "read.js"].map((p) => readFileSync(here(`../../app/extension/${p}`), "utf8")).join("\n");
const record = process.argv.includes("--record");

const browser = await chromium.launch(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : {});
const page = await browser.newPage();
const inFrame = (code) => new Function(`${code}
  const { find, read } = commonty;
  const { fields, at } = read(document);
  const want = fields.map((x) => at(x.id).dataset.want ?? null);
  return { fields, want, got: find(fields) };`);

let failed = 0;
const kept = [];
const look = async (name) => {
  for (const [n, frame] of page.frames().entries()) {
    const { fields, want, got } = await frame.evaluate(`(${inFrame(source)})()`);
    const roles = fields.map(() => null);
    for (const g of got) for (const [role, ids] of Object.entries(g.fields)) for (const id of ids) roles[id] = `${g.kind}:${role}`;
    if (JSON.stringify(roles) !== JSON.stringify(want)) { failed++; console.log(`FAIL ${name}${n ? ` (frame ${n})` : ""}\n  want ${JSON.stringify(want)}\n  got  ${JSON.stringify(roles)}`); }
    if (fields.length) kept.push({ name: `${name}${n ? `, frame ${n}` : ""}`, want, fields });
  }
};
for (const form of forms) {
  await page.setContent(`<!doctype html><html><body>${form.html}</body></html>`);
  if (!form.html.includes("x-")) await look(form.name);
  if (form.then) { await page.evaluate(form.then); await look(`${form.name}, after`); }
}

// what it costs: a long page of 3,000 elements with 60 fields, and one with none
const cost = async (html) => {
  await page.setContent(html);
  return page.evaluate(`(() => { ${source}
    const { find, read } = commonty;
    const once = () => { const t = performance.now(); const r = read(document); find(r.fields); return performance.now() - t; };
    const first = once(); const all = Array.from({ length: 50 }, once).sort((a, b) => a - b);
    return { first, middle: all[25], most: all[49] }; })()`);
};
const row = `<div><p>Words <b>and</b> <a href="#">links</a></p></div>`;
const none = await cost(row.repeat(600));
const many = await cost(row.repeat(600) + `<form>${`<label>Field <input name="a"></label>`.repeat(60)}<button>Save</button></form>`);
const ms = (c) => `first ${c.first.toFixed(1)} ms, middle ${c.middle.toFixed(1)}, most ${c.most.toFixed(1)}`;
console.log(`${kept.length} readings of ${forms.length} forms, ${failed} wrong\n3,000 elements, no field: ${ms(none)}\n3,000 elements, 60 fields: ${ms(many)}\n${browser.browserType().name()} ${browser.version()}`);
await browser.close();
if (record && !failed) writeFileSync(here("fields.json"), `[\n${kept.map((k) => JSON.stringify(k)).join(",\n")}\n]\n`);
process.exit(failed ? 1 : 0);

// One app's pages in a real window, over made-up answers: each filled, empty,
// refused and not answered yet, at a desktop's, a small laptop's and a phone's
// size. `look` opens every page in every state and says what is wrong there.
import { mkdir, writeFile } from "node:fs/promises";
import { availableParallelism } from "node:os";
import { join } from "node:path";
import { SETTLES, browser, page, serve } from "./corner.mjs";

const SIZES = [[1440, 900], [1280, 720], [390, 844]];

// what is wrong with the page as it stands, in words: only what is in the
// topmost popup, where one is open
const WRONG = `(() => {
  const root = [...document.querySelectorAll(".c-popup")].pop() ?? document.querySelector("#view"), found = [];
  const seen = (e) => e.checkVisibility() && e.getClientRects().length > 0;
  if (!root.innerText.trim()) found.push("a blank page");
  for (const bad of ["[object", "undefined", "null", "NaN"]) if (root.innerText.includes(bad)) found.push("the words " + bad);
  if (document.documentElement.scrollWidth > innerWidth) found.push("wider than the window");
  const parts = [...root.querySelectorAll("button, input, select, textarea, a, h1, h2, code, p, .mono, c-badge")].filter(seen);
  const name = (e) => JSON.stringify((e.ariaLabel || e.textContent || e.value || e.tagName).trim().slice(0, 40));
  const box = (e) => e.matches("button, input, select, textarea, c-badge");
  // the lines of what is written, not the element's own box: words run past it
  const lines = (e) => { if (box(e)) return [e.getBoundingClientRect()]; const r = document.createRange(); r.selectNodeContents(e); return [...r.getClientRects()]; };
  // what a scrolling part or a shortened line hides is not seen
  const shown = (e, r) => { let s = { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
    for (let p = e; p && p !== document.documentElement; p = p.parentElement) { const c = getComputedStyle(p); if (c.overflowX === "visible" && c.overflowY === "visible") continue;
      const q = p.getBoundingClientRect(); s = { left: Math.max(s.left, q.left), right: Math.min(s.right, q.right), top: Math.max(s.top, q.top), bottom: Math.min(s.bottom, q.bottom) }; } return s; };
  const over = (p, q, by = 1) => Math.min(p.right, q.right) - Math.max(p.left, q.left) > by && Math.min(p.bottom, q.bottom) - Math.max(p.top, q.top) > by;
  const at = new Map(parts.map((e) => [e, lines(e).map((r) => shown(e, r)).filter((r) => r.right > r.left && r.bottom > r.top)]));
  for (const e of parts) {
    if (e.matches("button") && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== "visible") found.push(name(e) + " is cut off");
    // out of the window itself, or of a part that scrolls sideways only to reach it
    if (lines(e).some((r) => r.width && (r.right > innerWidth + 1 || r.left < -1)) && !e.closest("[data-sideways]") && getComputedStyle(e).textOverflow !== "ellipsis") found.push(name(e) + " is out of the window");
  }
  // a button of its own over a list (.fab) hides no row that scrolls out from under it
  const clears = (e, r, on, q) => { if (!on.matches(".fab")) return false; let p = e.parentElement; while (p && !/auto|scroll/.test(getComputedStyle(p).overflowY)) p = p.parentElement;
    return Boolean(p) && !p.contains(on) && p.scrollHeight - p.clientHeight - p.scrollTop >= r.bottom - q.top; };
  parts.forEach((a, i) => parts.slice(i + 1).forEach((b) => {
    if (a.contains(b) || b.contains(a)) return;
    if (at.get(a).some((p) => at.get(b).some((q) => over(p, q) && !clears(a, p, b, q) && !clears(b, q, a, p)))) found.push(name(a) + " lies over " + name(b));
  }));
  return [...new Set(found)];
})()`;

// `app`: the page's made-up app, which answers as window.__mode says; `views`:
// [name, screen, its params, what is pressed there, what must be read there by
// mode]; `also`: more to look at in each window; `alone`: by mode, what takes
// long there and has a page of its own; `script`: the hash of an
// inline script the app's own policy allows
export async function look({ app, views, also = null, alone = {}, script = "" }) {
  const [web, chromium, pictures] = process.argv.slice(2);
  if (pictures) await mkdir(pictures, { recursive: true });
  const failed = [], jobs = SIZES.flatMap(([width, height]) => ["full", "empty", "refused", "waiting"].flatMap((mode) => [null, ...(alone[mode] ?? [])].map((does) => ({ width, height, mode, does, faults: [] })))), all = [...jobs];
  jobs.sort((a, z) => Boolean(z.does) - Boolean(a.does)); // the long ones first
  let looked = 0;
  const site = await serve(web, script), b = await browser(chromium);
  const one = async ({ width, height, mode, does, faults }) => {
    const p = await page(b, { width, height, script: `${SETTLES} window.__mode = "${mode}"; ${app}` });
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    for (const [view, screen, params, press, says = {}] of does ? [] : views) {
      const what = `${view}, ${mode}, ${width}x${height}`;
      await p.run(`import("./app.js").then((m) => { m.go("${screen}", ${JSON.stringify(params ?? {})}); })`);
      await p.settled();
      if (press) { await p.run(`(async () => { ${press} })()`); await p.settled(); }
      // what the view must say is waited for, up to 10 s: a slow machine draws later, never differently
      const READ = "([...document.querySelectorAll('.c-popup')].pop() ?? document.querySelector('#view')).innerText";
      const must = (says[mode] ?? []).filter(([, there]) => there).map(([words]) => words);
      let read0 = await p.run(READ);
      for (const end = Date.now() + 10000; Date.now() < end && !must.every((w) => String(read0).includes(w));) { await p.run("new Promise(requestAnimationFrame)"); read0 = await p.run(READ); }
      for (const w of await p.run(WRONG)) faults.push(`${what}: ${w}`);
      const read = await p.run(READ);
      for (const [words, there] of says[mode] ?? []) if (read.includes(words) !== there) faults.push(`${what}: ${there ? "does not say" : "says"} ${JSON.stringify(words)}`);
      looked++;
      if (pictures) await writeFile(join(pictures, `${view}-${mode}-${width}.png`), await p.shot());
    }
    if (does ?? also) for (const w of await (does ? does(p, width) : also(p, mode, width))) faults.push(`${mode}, ${width}x${height}: ${w}`);
    await p.close();
  };
  // each size and state on a page of its own, side by side, one for each processor
  await Promise.all(Array.from({ length: availableParallelism() }, async () => {
    for (let j; (j = jobs.shift());) await one(j).catch((e) => j.faults.push(`${j.mode}, ${j.width}x${j.height}: ${e.stack ?? e}`));
  }));
  for (const j of all) failed.push(...j.faults);
  await b.close();
  site.close();
  for (const f of failed) console.error(f);
  console.log(`${looked} pages looked at, ${failed.length} faults`);
  process.exit(failed.length ? 1 : 0);
}

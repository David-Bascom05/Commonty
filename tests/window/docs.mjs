// Docs in a real window with the real guides: its folders fold, a guide has
// the window's width at every size, a search says each guide once in a few
// wrapped lines, a guide found opens, and the headings beside a guide follow
// the reading.
//   node docs.mjs <app/web> <docs/guide> <chromium> [folder for pictures]
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const [web, guide, chromium, pictures] = process.argv.slice(2);
const written = (await readdir(guide, { recursive: true })).filter((f) => f.endsWith(".md")).sort();
// as the app's build writes them (app/tauri/build.rs)
const bundle = (await Promise.all(written.map(async (f) => `${f.slice(0, -3)}\0${await readFile(join(guide, f), "utf8")}\0`))).join("");
const FILES = { "guide/order.json": await readFile(join(guide, "order.json"), "utf8"), "guide/pages.txt": bundle };
const APP = `
  const files = ${JSON.stringify(FILES)}, real = window.fetch;
  window.fetch = (path, ...o) => (files[path] === undefined ? real(path, ...o) : Promise.resolve(new Response(files[path])));
  window.__TAURI__ = { event: { listen: () => Promise.resolve(() => {}) }, core: { convertFileSrc: () => "photo://localhost/", invoke: (name) =>
    name === "status" ? Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["files"], settings: {} }) : new Promise(() => {}) } };`;

const bad = [];
let held = 0;
const check = (what, ok, got = "") => { if (ok) held++; else bad.push(`${what}${got === "" ? "" : `: ${JSON.stringify(got)}`}`); };
const site = await serve(web), b = await browser(chromium);
const shot = async (p, name) => { if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}.png`), await p.shot()); } };
async function opened(o, id) {
  const p = await page(b, { script: APP, still: true, ...o });
  await p.open(site.url);
  await p.until(`import('/app.js').then((m) => { m.go('docs', ${JSON.stringify(id ? { page: id } : {})}); return true; })`);
  await p.until("document.querySelector('.doc-page h1')", "a guide");
  await p.rest();
  return p;
}
const middle = (p, find) => p.run(`(() => { const e = ${find}; e.scrollIntoView({ block: "nearest" }); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
const leaf = (path) => `document.querySelector(${JSON.stringify(`.doc-list .leaf[data-path="${path}"]`)})`;

// a guide goes from the sidebar to its headings, and they to the window's edge
async function widths() {
  const p = await opened({ width: 1280, height: 800 }, "start-here/recovery-key");
  let last = 0;
  for (const [w, h] of [[900, 700], [1200, 800], [1280, 800], [1600, 900], [1920, 1080], [2560, 1440], [3440, 1440]]) {
    await p.resize(w, h);
    await p.rest();
    const is = await p.run(`(() => { const r = (q) => document.querySelector(q).getBoundingClientRect(), side = r(".doc-side"), text = r(".doc-page"), heads = r(".doc-heads"), size = parseFloat(getComputedStyle(document.querySelector(".doc-page .md")).fontSize);
      const end = heads.width ? heads.left : innerWidth;
      return { before: text.left - side.right, after: end - text.right, edge: heads.width ? innerWidth - heads.right : 0, chars: text.width / size * 2, size, over: document.documentElement.scrollWidth - innerWidth }; })()`);
    check(`${w} wide: nothing left empty beside a guide`, is.before <= 48 && is.after <= 48 && is.edge <= 48, is);
    check(`${w} wide: its lines can be read`, is.chars <= 160 && is.size >= last, is);
    check(`${w} wide: nothing past the window`, is.over <= 0, is);
    last = is.size;
    await shot(p, `docs-${w}`);
  }
  await p.close();
}

// in a very wide window a guide's text goes on beside its picture, which keeps its size
async function pictured() {
  const p = await opened({ width: 2560, height: 1440 }, "apps/files/index");
  const is = await p.run(`(() => { const i = document.querySelector(".doc-page .md img"); if (!i) return null; const a = i.parentElement.getBoundingClientRect(), all = [...document.querySelectorAll(".doc-page .md > :not(:has(> img))")].map((e) => e.getBoundingClientRect());
    return { wide: a.width, edge: document.querySelector(".doc-page").getBoundingClientRect().right - a.right, beside: all.filter((r) => r.top < a.bottom && r.bottom > a.top && r.left < a.left).length }; })()`);
  check("2560 wide: the text goes on beside a picture", is && is.wide >= 900 && is.edge < 1 && is.beside > 0, is);
  await shot(p, "docs-picture-2560");
  await p.close();
}

// folders fold by a press, one in another, and every name is whole
async function folds() {
  const p = await opened({ width: 1280, height: 800 });
  const press = async (path) => { await p.click(...await middle(p, leaf(path))); await p.rest(); };
  const shown = (path) => p.run(`Boolean(${leaf(path)})`);
  check("an app's folder is closed at first", !await shown("Apps/Files") || !await shown("apps/files/index"));
  if (!await shown("Apps/Files")) await press("Apps");
  await press("Apps/Files");
  check("a press opens it", await shown("apps/files/index"));
  check("no name is cut", await p.run(`[...document.querySelectorAll(".doc-list .label")].filter((l) => l.scrollWidth > l.clientWidth || l.scrollHeight > l.clientHeight + 1).map((l) => l.textContent).join()`) === "");
  check("no row lies over the next", await p.run(`(() => { const r = [...document.querySelectorAll(".doc-list .leaf")].map((l) => l.getBoundingClientRect()); return r.every((q, i) => !i || q.top >= r[i - 1].bottom - 0.5); })()`));
  await shot(p, "docs-folders");
  await press("Apps/Files");
  check("a press closes it", !await shown("apps/files/index") && await shown("Apps/Files"));
  await press("Apps");
  check("and the folder it is in", !await shown("Apps/Files"));
  await p.close();
}

// what is found: each guide once, its title whole, at most two lines of it; a press opens it
async function finds() {
  for (const o of [{ width: 1280, height: 800 }, { width: 1920, height: 1080 }, { width: 390, height: 844, coarse: true }]) {
    const p = await opened(o), at = `${o.width} wide`;
    for (const words of ["recovery key", "delete", "terminal"]) {
      await p.run(`(() => { document.querySelector(".doc-side input").value = ${JSON.stringify(words)}; document.querySelector(".doc-side input").dispatchEvent(new Event("input", { bubbles: true })); })()`);
      await p.rest();
      const is = await p.run(`(() => { const all = [...document.querySelectorAll(".doc-found")], list = document.querySelector(".doc-list");
        return { many: all.length, once: new Set(all.map((r) => r.dataset.page)).size === all.length, wide: list.scrollWidth - list.clientWidth,
          cut: all.filter((r) => { const t = r.querySelector(".title"); return t.scrollWidth > t.clientWidth; }).length,
          long: all.filter((r) => { const x = r.querySelector(".text"); return x.getBoundingClientRect().height > 2 * parseFloat(getComputedStyle(x).lineHeight) + 1; }).length }; })()`);
      check(`${at}, "${words}": short results, each guide once`, is.many > 1 && is.once && is.wide <= 0 && !is.cut && !is.long, is);
    }
    if (o.width < 1900) await shot(p, `docs-found-${o.width}`);
    const n = Math.min(2, await p.run(`document.querySelectorAll(".doc-found").length`) - 1), found = `document.querySelectorAll(".doc-found")[${n}]`;
    const title = await p.run(`${found}.querySelector(".title").textContent`), to = await middle(p, found);
    await (o.coarse ? p.tap(...to) : p.click(...to));
    await p.until(`document.querySelector(".doc-page h1").textContent === ${JSON.stringify(title)}`, `${at}: the guide pressed`).then(() => check(`${at}: a guide found opens`, true), (e) => check(e.message, false));
    check(`${at}: it is in view`, await p.run(`(() => { const r = document.querySelector(".doc-page").getBoundingClientRect(); return r.width > 300 && r.right <= innerWidth && r.top < innerHeight; })()`));
    await p.close();
  }
}

// the headings at the right: the one being read is marked, each has its turn
// from the top to the end, and one pressed is marked though the end is near
async function follows() {
  for (const [w, h] of [[1200, 700], [1920, 700]]) {
    const p = await opened({ width: w, height: h }, "start-here/recovery-key"), at = `${w} wide`;
    const on = () => p.run(`[...document.querySelectorAll(".doc-heads a[aria-current]")].map((a) => a.textContent).join("|")`);
    const all = await p.run(`[...document.querySelectorAll(".doc-page .md :is(h2, h3)")].map((x) => x.textContent)`);
    check(`${at}: the first heading is marked at the top`, await on() === all[0], await on());
    const seen = [];
    const most = await p.run(`(() => { const m = document.querySelector(".doc-main"); return m.scrollHeight - m.clientHeight; })()`);
    check(`${at}: the guide is longer than the window`, most > 100, most);
    for (let y = 0; y <= most; y += Math.max(8, most / 60)) {
      await p.run(`document.querySelector(".doc-main").scrollTop = ${Math.ceil(y)}`);
      await p.rest();
      const now = await on();
      if (now !== seen.at(-1)) seen.push(now);
    }
    check(`${at}: each heading has its turn, in order`, seen.join() === all.join(), seen);
    await shot(p, `docs-reading-${w}`);
    for (const i of [all.length - 1, all.length - 2, 0]) {
      await p.click(...await middle(p, `document.querySelectorAll(".doc-heads a")[${i}]`));
      await p.rest();
      const is = await p.run(`(() => { const r = document.querySelectorAll(".doc-page .md :is(h2, h3)")[${i}].getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()`);
      check(`${at}: "${all[i]}" pressed is marked and in view`, is && await on() === all[i], await on());
    }
    await p.close();
  }
}

for (const part of [widths, folds, finds, follows, pictured]) try { await part(); } catch (e) { bad.push(`stopped: ${e.message}`); }
await b.close();
site.close();
for (const x of bad) console.error(`docs: ${x}`);
if (!bad.length) console.log(`docs: all ${held} held`);
process.exit(bad.length ? 1 : 0);

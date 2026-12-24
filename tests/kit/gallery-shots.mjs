// Pictures of the gallery, a part each, and the whole page on a phone, in
// high contrast and in the system's own colours.
//   node tests/kit/gallery-shots.mjs <folder> [address]     (serve.sh runs)
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)("playwright");
const [out = "shots", url = "http://127.0.0.1:8773/gallery.html"] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const faults = [];
const page = async (options) => {
  const p = await (await browser.newContext({ deviceScaleFactor: 2, viewport: { width: 1180, height: 900 }, ...options })).newPage();
  p.on("console", (m) => { if (["error", "warning"].includes(m.type())) faults.push(m.text()); });
  p.on("pageerror", (e) => faults.push(String(e)));
  await p.goto(url);
  await p.waitForSelector("body[data-drawn]");
  // the whole page, not its scrolling part
  await p.addStyleTag({ url: "gallery-whole.css" });
  await p.evaluate(() => Promise.all([...document.images].map((i) => { i.loading = "eager"; return i.decode().catch(() => {}); })));
  return p;
};
const p = await page({});
for (const s of await p.$$(".kg-part")) await s.screenshot({ path: `${out}/${(await s.getAttribute("id")).slice(5)}.png` });
for (const [name, options] of Object.entries({
  phone: { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true },
  contrast: { contrast: "more", deviceScaleFactor: 1 },
  "system-colours": { forcedColors: "active", deviceScaleFactor: 1 },
})) {
  // a window as tall as the page: a full-page picture loses the system's colours
  const all = await page(options);
  await all.setViewportSize({ width: all.viewportSize().width, height: await all.evaluate(() => Math.ceil(document.body.getBoundingClientRect().height)) });
  await all.screenshot({ path: `${out}/all-${name}.png` });
}
await browser.close();
for (const f of faults) console.error(f);
process.exit(faults.length ? 1 : 0);

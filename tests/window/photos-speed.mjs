// How fast Photos opens and scrolls with 20,000 made-up photos, in numbers,
// to set beside those of another version of the same pages:
//   node photos-speed.mjs <app/web> <chromium>   (ONLY=computer or phone for one size,
// TILES=small or large for one size of tile)
// Chromium's own count of the page's work (script, style, layout), a frame.
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const middle = (l) => [...l].sort((x, y) => x - y)[Math.floor(l.length / 2)];
const r1 = (n) => Math.round(n * 10) / 10, r2 = (n) => Math.round(n * 100) / 100;
const out = {};
for (const [name, width, height] of [["computer", 1600, 900], ["phone", 390, 844]].filter(([n]) => (process.env.ONLY ?? n) === n)) {
  const p = await page(b, { width, height, script: DEVICE({ photos: 20000, years: 10 }) });
  await p.open(site.url);
  if (process.env.TILES) { await p.run(`localStorage.setItem("photos.tiles", "${process.env.TILES}")`); await p.open(site.url); }
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 1)");
  await p.send("Performance.enable");
  const work = async () => Object.fromEntries((await p.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));
  // opened again and again with nothing kept but the engine's own code
  const opens = await p.run(`(async () => {
    const app = await import("./app.js"), ph = await import("./screens/photos/photos.js"), wait = (ms) => new Promise((r) => setTimeout(r, ms)), out = [];
    for (let i = 0; i < 12; i++) {
      app.go("photoImport", {}); await wait(120);
      ph.forgetMonths();
      app.go("photos", { view: "timeline" });
      while (!(window.__photos?.first >= 0)) await wait(2);
      out.push([window.__photos.opened, window.__photos.first, window.__photos.drawMax]);
      await wait(150);
    }
    return out.slice(2);
  })()`);
  const fling = async (px, frames) => {
    await p.run("(async () => { const s = document.querySelector('.ph-scroll'); s.scrollTop = 0; await new Promise((r) => setTimeout(r, 700)); window.__photos.drawMax = 0; window.__photos.blank = 0; })()");
    const was = await work();
    const gaps = await p.run(`new Promise((done) => { const s = document.querySelector(".ph-scroll"), gaps = []; let n = 0, last = performance.now();
      const step = (t) => { gaps.push(t - last); last = t; if (++n > ${frames}) return done(gaps.slice(2)); s.scrollTop += ${px}; requestAnimationFrame(step); }; requestAnimationFrame(step); })`);
    const now = await work(), each = (k) => r2(((now[k] - was[k]) * 1000) / frames);
    return { script: each("ScriptDuration"), style: each("RecalcStyleDuration"), layout: each("LayoutDuration"), task: each("TaskDuration"),
      longestDraw: r1(await p.run("window.__photos.drawMax")), blank: await p.run("window.__photos.blank"), late: gaps.filter((g) => g > 25).length };
  };
  out[name] = { opened: r1(middle(opens.map((o) => o[0]))), firstPicture: r1(middle(opens.map((o) => o[1]))), openDraw: r1(middle(opens.map((o) => o[2]))),
    slow: await fling(20, 240), fast: await fling(160, 240), bar: await fling(3000, 120), elements: await p.run("document.querySelectorAll('.ph-scroll *').length") };
  await p.close();
}
await b.close();
site.close();
console.log(JSON.stringify(out, null, 1).replace(/\n {3,}/g, " ").replace(/\n {2}\}/g, " }"));

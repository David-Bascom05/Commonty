// How soon the next photo is there, in a library of 100,000 made-up ones
// (docs/design/photos.md, Looking at one photo):
//   node photos-next.mjs <app/web> <chromium>   (PHOTOS=20000 for another number)
// For each press of the arrow: the page's own work in it, and the frames until
// the next photo's picture is the one in the page, decoded. One frame is the
// least there is
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium] = process.argv.slice(2), count = Number(process.env.PHOTOS ?? 100_000);
const site = await serve(web), b = await browser(chromium), out = {};
for (const [name, width, height] of [["computer", 1600, 900], ["phone", 390, 844]]) {
  const p = await page(b, { width, height, script: DEVICE({ photos: count, years: 15 }) });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 1)");
  await p.run("import('./app.js').then((a) => { a.go('photos', { view: 'timeline' }); })");
  await p.until("document.querySelector('.ph-tile :is(canvas, img)')", "the grid");
  // the middle of the library
  await p.run("(() => { const s = document.querySelector('.ph-scroll'); s.scrollTop = s.scrollHeight / 2; })()");
  await p.until("(() => { const t = [...document.querySelectorAll('.ph-tile')].find((t) => t.entry && t.getBoundingClientRect().top > 150); return t?.querySelector('canvas, img'); })()", "its middle");
  await p.run("[...document.querySelectorAll('.ph-tile')].find((t) => t.entry && t.getBoundingClientRect().top > 150).click()");
  await p.until("document.querySelector('.ph-pic img') && document.querySelector('.ph-strip')", "a photo is open");
  for (const [how, pause] of [["looked at", 400], ["pressed fast", 120]]) {
    out[`${name}, ${how}`] = await p.run(`(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms)), shown = () => document.querySelector(".ph-pic img"), frame = () => new Promise(requestAnimationFrame);
      const work = [], frames = [], took = [];
      await wait(1200);
      for (let i = 0; i < 60; i++) {
        await frame();
        const was = shown()?.src, drew = window.__dev.drawing ?? 0, t0 = performance.now();
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
        const own = performance.now() - t0 - ((window.__dev.drawing ?? 0) - drew); // without the stand-in's own
        let n = 0, film = false;
        while (true) {
          await frame(); n++;
          const img = shown();
          if (img && img.src !== was && img.complete && img.naturalWidth) break;
          film = Boolean(document.querySelector(".ph-viewer video")) || (!img && /play here/.test(document.querySelector(".ph-stage").textContent)); // not what is asked here
          if (film) break;
          if (n > 300) throw new Error("the next photo did not come");
        }
        if (!film) { work.push(own); took.push(performance.now() - t0); frames.push(n); }
        await wait(${pause});
      }
      const at = (l, q) => Math.round([...l].sort((a, b) => a - b)[Math.min(l.length - 1, Math.floor(l.length * q))] * 10) / 10;
      return { photos: work.length, work: [at(work, 0.5), at(work, 0.95), at(work, 1)], frames: [at(frames, 0.5), at(frames, 0.95), at(frames, 1)], ms: [at(took, 0.5), at(took, 0.95), at(took, 1)] };
    })()`);
  }
  await p.close();
}
await b.close();
site.close();
for (const [k, v] of Object.entries(out)) console.log(k, JSON.stringify(v));

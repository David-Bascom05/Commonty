// Photos found by what they show, in a real window: under those found by name,
// the nearest first, opened and moved through like any; and in Settings how
// far the look at the library is.
//   node photos-looks.mjs <app/web> <chromium> [folder for pictures]
// The app's own pages with a made-up device (photos-device.mjs)
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";
import { DEVICE } from "./photos-device.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const AT = "window.__dev.all.findIndex((e) => e.id === (document.querySelector('.ph-viewer .ph-video')?.dataset.id ?? window.__dev.asked.filter((a) => a.do === 'details').at(-1)?.id))";
const site = await serve(web), b = await browser(chromium);
for (const size of [{ width: 1280, height: 800 }, { width: 390, height: 844, coarse: true }]) {
  const at = `at ${size.width}: `;
  const p = await page(b, { ...size, script: DEVICE({ photos: 120, years: 1 }) });
  const picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `looks-${name}-${size.width}.png`), await p.shot()); };
  const settles = async (what, why) => { try { await p.until(what, at + why); } catch { hold(false, at + why); } };
  const go = (name, params) => p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(name)}, ${JSON.stringify(params)}))`);
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("window.__dev.ready.then(() => 0)");
  await p.run("__dev.searches.lake = (e) => e.name === 'IMG_0003.JPG'; __dev.like.lake = [70, 12, 41, 3]; __dev.like.dog = [30, 9]; 0");

  await go("photos", { view: "search/lake", query: "lake" });
  const tiles = "[...document.querySelectorAll('.ph-tile')].map((t) => __dev.all.findIndex((e) => e.id === t.dataset.id)).join()";
  await settles(`${tiles} === '3,70,12,41'`, "what is called so first, then what looks like it, the nearest first, none twice");
  hold(await p.run("document.querySelector('.ph-sizer').textContent.includes('Looks like this')"), at + "it is said which these are");
  await picture("search");
  // opened, and on to the next
  await p.run("document.querySelectorAll('.ph-tile')[1].click()");
  await settles(`${AT} === 70`, "the one chosen");
  await p.key("ArrowRight");
  await settles(`${AT} === 12`, "and the next is the next nearest");
  await p.key("ArrowLeft");
  await p.key("ArrowLeft");
  await settles(`${AT} === 3`, "and back to those found by name");
  await picture("open");
  // nothing is called so: these alone
  await go("photos", { view: "search/dog", query: "dog" });
  await settles(`${tiles} === '30,9'`, "what only looks like the words");
  await picture("alone");

  // Settings say how far it is, by themselves
  await p.run("__dev.looked = { on: true, looks: true, getting: { got: 90e6, size: 411e6 }, wifi: false, failed: null, seen: 0, of: 3000 }; 0");
  await go("photosSettings", {});
  const says = (words) => `document.querySelector('.ph-looked:not([hidden])')?.textContent === ${JSON.stringify(words)}`;
  await settles(says("Downloading the search, 21 %"), "how far the download is");
  await p.run("Object.assign(__dev.looked, { getting: null, seen: 1200 }); 0");
  await settles(says("1,200 of 3,000 photos can be searched by what is in them"), "how far the look is, without being asked");
  await p.run("document.querySelector('.ph-looked').scrollIntoView({ block: 'center' })");
  await picture("settings");
  await p.run("document.querySelector('[data-key=looks] c-toggle button').click()");
  await settles("!__dev.looked.on && document.querySelector('.ph-looked').hidden", "switched off, nothing is said");
  await p.close();
}
site.close();
await b.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("photos are found by what they show");

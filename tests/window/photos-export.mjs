// Photos' export in a real window, wide and on a phone's width: what is asked
// is what was chosen, the PIN only goes with hidden photos, and the page says
// how far it is, what could not be read, and how it ended.
//   node photos-export.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers (corner.mjs); nothing is asked of
// any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const none = { there: false, running: false };
  const dev = (window.__dev = { asked: [], state: none });
  const answers = {
    session: () => ({ token: "t" }), trashKept: () => ({ days: 30 }), switches: () => [], backupView: () => ({ folders: [], running: false, failed: [], done: 0, total: 0 }),
    memoriesAway: () => [], looked: () => ({ on: false }), peopleModel: () => ({ on: false, models: [] }), selectModel: () => ({ offered: false }),
    exportLook: (a) => ({ photos: a.year ? 2310 : a.album ? 214 : 18516, bytes: a.year ? 9.1e9 : a.album ? 6.4e8 : 84.3e9, people: true, years: [2026, 2025, 1974], albums: [{ id: "a1", name: "Hallstatt" }, { id: "a2", name: "A very long name of an album that somebody gave to the photos of one summer by the lake" }] }),
    exportPick: () => ({ folder: "/home/ann/Documents" }),
    exportStart: () => { dev.state = { there: true, running: true, over: false, total: 2310, done: 812, written: 0, gone: 0, missing: [], missed: 0, stage: "Exporting", folder: "/home/ann/Documents", zips: [] }; return { photos: 2310 }; },
    exportState: () => dev.state,
    exportStop: () => (dev.state = { ...dev.state, running: false, stage: "Stopped" }),
    exportAgain: () => (dev.state = { ...dev.state, running: true }),
    exportForget: () => (dev.state = none),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: async (name, args) => {
    if (name === "status") return { setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {} };
    if (name !== "photos") return new Promise(() => {});
    dev.asked.push({ ...args.action, pin: args.pin });
    return structuredClone(answers[args.action.do]?.(args.action) ?? { ok: true });
  } } };
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
for (const size of [{ width: 1280, height: 800 }, { width: 390, height: 844, coarse: true }]) {
  const p = await page(b, { ...size, scale: 2, script: APP }), at = ` at ${size.width}`;
  const picture = async (name) => { if (!pictures) return; await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}-${size.width}.png`), await p.shot()); };
  const button = (label) => `[...document.querySelectorAll('.ph-main button, c-settings c-row button')].find((x) => x.textContent.trim() === ${JSON.stringify(label)} && x.checkVisibility())`;
  const settles = async (what, why) => { try { await p.until(what, why + at); } catch { hold(false, why + at); } };
  const press = async (label) => { await p.until(`${button(label)} && !${button(label)}.disabled`, `a button ${label}${at}`); await p.run(`${button(label)}.click()`); };
  const says = (text) => `document.querySelector('.ph-main').innerText.includes(${JSON.stringify(text)})`;
  const flip = (label) => p.run(`document.querySelector('.ph-main c-toggle [aria-label=${JSON.stringify(label)}]').click()`);
  const select = (n, value) => p.run(`(() => { const s = document.querySelectorAll('.ph-main c-select select')[${n}]; s.value = ${JSON.stringify(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  const last = (what) => p.run(`window.__dev.asked.filter((a) => a.do === ${JSON.stringify(what)}).at(-1)`);
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  await p.run("import('./app.js').then((m) => m.go('photosSettings', {}))");
  await p.until(button("Export"), "the row in Photos settings");
  await p.run(`${button("Export")}.scrollIntoView({ block: "center" })`);
  await picture("export-settings");
  await press("Export");
  await settles(says("18,516 photos, 84.3 GB"), "how much there is");
  await settles(`${button("Export")}.disabled`, "nothing begins without a folder");
  await picture("export-choose");
  await select(0, "year:2026");
  await settles(says("2,310 photos, 9.1 GB"), "a year's");
  await select(1, "10000000000");
  await press("Choose");
  await settles(says("/home/ann/Documents"), "the folder picked");
  await flip("Hidden photos");
  await settles("document.querySelector('.ph-main c-pin').checkVisibility()", "the PIN is asked with hidden photos");
  await p.run("document.querySelector('.ph-main c-pin').value = '123456'");
  await picture("export-hidden");
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `no wider than the window${at}`);
  await press("Export");
  await settles(says("812 of 2,310 photos"), "how far it is");
  const asked = await last("exportStart");
  hold(asked.year === 2026 && asked.size === 10e9 && asked.hidden === true && asked.people === false && asked.pin === "123456", `what was chosen is asked, ${JSON.stringify(asked)}${at}`);
  hold(!await p.run("document.querySelector('.ph-main c-pin').value"), `the PIN is not kept${at}`);
  await picture("export-running");
  await press("Stop");
  await settles(`${says("Stopped")} && ${button("Go on")}`, "stopped, and can go on");
  await picture("export-stopped");
  await press("Go on");
  await settles(button("Stop"), "goes on");
  await p.run("window.__dev.state = { ...window.__dev.state, running: false, over: true, stage: 'Done', done: 2308, written: 2308, missed: 1, gone: 1, missing: [{ file: 'Photos/2026/07 July/MVI_0007.MOV', why: 'no box has it' }] }");
  await settles(`${says("2,308 of 2,310 photos exported and read back")} && ${says("MVI_0007.MOV: no box has it")}`, "how it ended, and what could not be read by name");
  await settles(`${button("Export")}?.disabled === false`, "and another can begin");
  await picture("export-over");
  await press("Export");
  await p.until("window.__dev.asked.filter((a) => a.do === 'exportStart').length === 2", "a second one");
  hold((await last("exportStart")).hidden === false && (await last("exportStart")).pin === null, `no hidden ones and no PIN unless ticked again${at}`);
  // what was selected, in the one list
  await p.run("window.__dev.state = { there: false, running: false }; import('./app.js').then((m) => m.go('photoExport', { ids: ['ab', 'cd'] }))");
  await settles("[...document.querySelectorAll('.ph-main c-select option')].some((o) => o.textContent === '2 photos selected')", "the photos selected");
  hold(JSON.stringify((await last("exportLook")).ids) === '["ab","cd"]', `and only those are looked at${at}`);
  await p.close();
}
await b.close();
await site.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log("Photos' export: as it should be");

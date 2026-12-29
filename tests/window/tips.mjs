// The tooltip of a name in a list, in a real window under a real mouse:
// shown only where the name is cut off, by the page and never by the system
// (whose tooltip is a window over the page, and takes the click meant for the
// row under it), and a click where it lies reaches that row.
//   node tips.mjs <app/web> <chromium>
// Pages' sidebar with made-up answers (corner.mjs); nothing is asked of any
// network.
import { browser, page, serve } from "./corner.mjs";

const LONG = "A page with a name far too long for the side of the window it stands in";
const APP = `(() => {
  // the list of what was loaded ends at 250 files, and the app has more: tip.js would be missing in it
  performance.setResourceTimingBufferSize(10_000);
  const tree = ["Welcome", "Costs", ${JSON.stringify(LONG)}, "Family trip"].map((title, i) => ({ id: "p" + i, title, icon: "", kind: "page", parent: null, section: "private" }));
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["pages"], settings: {} });
    if (name !== "pages") return new Promise(() => {});
    const { do: what, page } = args.action;
    if (what === "open") return Promise.resolve({ behind: null, deleted: {}, last: "p0", prefs: {}, problems: [], said: null, spaces: [], tree });
    if (what === "read") return Promise.resolve({ blocks: [{ id: "b", type: "text", text: "" }], drawn: 1, icon: "", title: tree.find((n) => n.id === page).title });
    return Promise.resolve({ ok: true });
  } } };
})();`;

const [web, chromium] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium), p = await page(b, { width: 1000, height: 700, script: APP });
await p.open(site.url);
await p.until("document.querySelector('.home-page .app')", "Home");
await p.run("window.__went = import('./app.js').then((m) => m.go('pages', { page: 'p0' }))");
await p.until("document.querySelectorAll('.pages-side .label').length === 4", "the sidebar");
await p.until("performance.getEntriesByType('resource').some((r) => r.name.endsWith('/kit/tip.js'))", "the kit's later parts");
await p.rest();

const row = (i) => p.run(`(() => { const r = document.querySelectorAll('.pages-side .label')[${i}].getBoundingClientRect(); return [r.x + 12, r.y + r.height / 2]; })()`);
const on = () => p.run("document.querySelector('.pages-side .leaf.on .label').textContent");
const tip = () => p.run("document.querySelector('.c-tip')?.textContent ?? null");
// what the system would draw a tooltip of: a title at the mouse or around it
const system = (x, y) => p.run(`(() => { for (let e = document.elementFromPoint(${x}, ${y}); e; e = e.parentElement) if (e.getAttribute("title")) return e.getAttribute("title"); return null; })()`);
const longer = () => new Promise((r) => setTimeout(r, 900));

// a name shown whole: opened, and the mouse left on it
let at = await row(0);
await p.click(...at); await longer();
await p.move(at[0] + 1, at[1]); await longer();
hold(await system(...at) === null, "no title is left to the system under the mouse");
hold(await tip() === null, "a name shown whole has no tooltip");
await p.click(...await row(1)); await p.rest();
hold(await on() === "Costs", `the first click on the row below opens it (${await on()} is open)`);

// one cut off: shown whole beside it, and in the way of nothing
at = await row(2);
await p.click(...at); await longer();
await p.move(at[0] + 1, at[1]); await longer();
hold(await tip() === LONG, `a name cut off is shown whole (${await tip()})`);
hold(await system(...at) === null, "no title is left to the system under the mouse, cut off");
const under = await p.run(`(() => { const t = document.querySelector('.c-tip'); if (!t) return null; const r = t.getBoundingClientRect();
  const row = [...document.querySelectorAll('.pages-side .label')].find((l) => { const q = l.getBoundingClientRect(); return q.y + q.height / 2 > r.top && q.y + q.height / 2 < r.bottom; }), q = row?.getBoundingClientRect();
  return row ? { name: row.textContent, at: [Math.max(q.x, r.x) + 5, q.y + q.height / 2] } : null; })()`);
hold(under, "the tooltip lies over a row of the list");
if (under) {
  // pressed where it lies, with it still there
  hold(await p.run(`document.querySelector('.c-tip') && !document.elementFromPoint(${under.at}).closest('.c-tip')`), "the tooltip takes no click");
  await p.click(...under.at); await p.rest();
  hold(await on() === under.name, `a click where the tooltip lies opens the row there (${await on()}, not ${under.name})`);
}

// away from it, each has its title again
await p.move(700, 600); await p.rest();
hold(await p.run("[...document.querySelectorAll('.pages-side .label')].every((l) => l.getAttribute('title') === l.textContent)"), "each name has its title again");
// a button of an icon alone: its title says what it is, and its name stays
const plus = await p.run("(() => { const r = document.querySelector('.pghead .ptadd[title=\"New page\"]').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()");
await p.move(...plus); await longer();
hold(await tip() === "New page", `a button's title is shown (${await tip()})`);
// a title with no other name for its element: kept for a screen reader
await p.move(700, 600);
await p.run("(() => { const x = document.createElement('button'); x.id = 'x'; x.title = 'Sort'; x.style.cssText = 'position:fixed;left:500px;top:500px;width:40px;height:40px'; document.body.append(x); })()");
await p.move(520, 520); await longer();
hold(await p.run("document.getElementById('x').getAttribute('aria-label')") === "Sort" && await tip() === "Sort", "a button named by its title alone keeps its name");
await p.run("document.getElementById('x').title = 'Sorted'");
await p.move(522, 520);
hold(await system(522, 520) === null, "a title set anew under the mouse is not left to the system");
await p.move(700, 600);
hold(await p.run("document.getElementById('x').title === 'Sorted' && !document.getElementById('x').hasAttribute('aria-label')"), "and is there again after");

await p.close();
await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of the tooltip's checks failed`); process.exit(1); }
console.log("A tooltip shows what is cut off, and takes no click");

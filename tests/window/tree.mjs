// A sidebar's tree (app/web/kit/tree.js) in a real window: Docs' own, with
// made-up pages, by press, key and drag, with a mouse and on a phone.
//   node tree.mjs <app/web> <chromium> [folder for pictures]
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const PAGES = [
  { id: "home", title: "Home", kind: "page" }, { id: "plans", title: "Plans", kind: "page", parent: "home", icon: "🚀" },
  { id: "spring", title: "Spring, with a name far longer than any sidebar is wide", kind: "page", parent: "plans" }, { id: "notes", title: "Notes", kind: "page" },
  { id: "costs", title: "Costs", kind: "database", parent: "notes" }, { id: "last", title: "", kind: "page" },
].map((p) => ({ parent: null, icon: null, section: "private", ...p }));
const APP = `
  window.__asked = [];
  window.__pages = ${JSON.stringify(PAGES)};
  window.__TAURI__ = { event: { listen: () => Promise.resolve(() => {}) }, core: { convertFileSrc: () => "photo://localhost/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["pages", "files", "mail"], settings: {} });
    if (name === "pages") {
      const a = args.action;
      window.__asked.push(a);
      if (a.do === "open") return Promise.resolve({ tree: window.__pages.map((p) => ({ ...p })), spaces: [], problems: [], deleted: {}, shortcuts: true, last: "home" });
      if (a.do === "move_page") { window.__pages.find((p) => p.id === a.page).parent = a.parent ?? null; return new Promise((r) => { window.__answer = () => r({}); if (!window.__late) r({}); }); }
    }
    return new Promise(() => {});
  } } };`;

const [web, chromium, pictures] = process.argv.slice(2);
const bad = [];
let held = 0;
const check = (what, ok, got = "") => { if (ok) held++; else bad.push(`${what}${got === "" ? "" : `: ${JSON.stringify(got)}`}`); };
const ROWS = "document.querySelectorAll('.pages-side c-tree .leaf')";
const names = `[...${ROWS}].map((r) => r.dataset.path).join()`;
const at = "document.activeElement?.dataset.path";
const place = (path, part = "") => `(() => { const b = document.querySelector('.pages-side .leaf[data-path=${path}]${part}').getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2, b.width, b.height]; })()`;

const site = await serve(web), b = await browser(chromium);
async function opened(o) {
  const p = await page(b, { script: APP, still: true, ...o });
  await p.open(site.url);
  await p.until("import('/app.js').then((m) => { m.go('pages'); return true; })");
  await p.until(`${ROWS}.length > 0`, "Docs with its pages");
  return p;
}
const shot = async (p, name) => { if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}.png`), await p.shot()); } };

async function mouse() {
  const p = await opened({ width: 1100, height: 760 });
  const press = async (path, part) => { const [x, y] = await p.run(place(path, part)); await p.click(x, y); };
  const asked = (what) => p.run(`JSON.stringify(window.__asked.filter((a) => a.do === ${JSON.stringify(what)}))`).then(JSON.parse);
  check("closed at first", await p.run(names) === "home,notes,last", await p.run(names));
  await press("home", " .twist");
  await press("plans", " .twist");
  check("folders in folders open in place", await p.run(names) === "home,plans,spring,notes,last", await p.run(names));
  check("an arrow opens nothing else", (await asked("open")).length === 1);
  check("each deeper by one step", await p.run(`(() => { const x = (n) => document.querySelector('.leaf[data-path=' + n + '] .name').getBoundingClientRect().x; return x("plans") - x("home") === 16 && x("spring") - x("plans") === 16; })()`));
  check("a long name is cut, not the row widened", await p.run(`(() => { const l = document.querySelector('.leaf[data-path=spring] .label'), t = document.querySelector('.pages-side'); return l.scrollWidth > l.clientWidth && t.scrollWidth <= t.clientWidth; })()`));
  await shot(p, "tree");
  const hidden = `getComputedStyle(document.querySelector('.leaf[data-path=notes] .acts')).visibility`;
  check("no buttons on a row at rest", await p.run(hidden) === "hidden");
  const [x, y] = await p.run(place("notes"));
  await p.move(x, y);
  check("a row's button under the mouse", await p.run(hidden) === "visible");

  // by key, from the row pressed last
  await p.run("document.querySelector('.leaf[data-path=home]').focus()");
  check("one row for Tab", await p.run(`[...document.querySelectorAll('.pages-side .leaf')].filter((r) => r.tabIndex === 0).length`) === 1);
  const keys = async (...l) => { for (const k of l) await p.key(k, { ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, ArrowRight: 39, Home: 36, End: 35, Enter: 13 }[k], k === "Enter" ? "\r" : undefined); };
  await keys("ArrowDown", "ArrowDown");
  check("Down", await p.run(at) === "spring", await p.run(at));
  await keys("ArrowLeft");
  check("Left goes to the folder it is in", await p.run(at) === "plans", await p.run(at));
  await keys("ArrowLeft");
  check("Left closes, and the keyboard stays", await p.run(names) === "home,plans,notes,last" && await p.run(at) === "plans", await p.run(at));
  await keys("ArrowRight", "ArrowRight");
  check("Right opens, and goes in", await p.run(at) === "spring", await p.run(at));
  await keys("End");
  check("End", await p.run(at) === "last");
  await keys("Home", "ArrowUp");
  check("Up from the first stays", await p.run(at) === "home");

  // dragged: into another, never into itself or what is in it
  const drag = (from, to) => p.run(`(() => { const row = (n) => document.querySelector('.pages-side .leaf[data-path=' + n + ']'), e = (n, t) => { const b = row(n).getBoundingClientRect(); row(n).dispatchEvent(new PointerEvent(t, { bubbles: true, cancelable: true, pointerType: "mouse", button: 0, clientX: b.x + 60, clientY: b.y + b.height / 2 })); };
    e("${from}", "pointerdown"); e("${to}", "pointermove"); e("${to}", "pointermove"); const lit = row("${to}").classList.contains("over"); e("${to}", "pointerup"); return lit; })()`);
  check("a page into itself", !await drag("home", "home"));
  check("a page into one inside it", !await drag("home", "spring"));
  check("a page into where it is", !await drag("plans", "home"));
  check("nothing was moved by these", (await asked("move_page")).length === 0);
  check("a page into another", await drag("last", "notes"));
  await p.until(`${names} === "home,plans,spring,notes,costs,last"`, "the page moved, in its folder, that one open");
  check("moved once", JSON.stringify((await asked("move_page")).map((a) => [a.page, a.parent])) === '[["last","notes"]]');

  // a drag that gave no click of its own: the next press is one, in the very same turn
  await p.run(`(() => { const row = (n) => document.querySelector('.pages-side .leaf[data-path=' + n + ']'), e = (n, t, C = PointerEvent) => { const b = row(n).getBoundingClientRect(); row(n).querySelector(".name").dispatchEvent(new C(t, { bubbles: true, cancelable: true, pointerType: "mouse", button: 0, clientX: b.x + 60, clientY: b.y + b.height / 2 })); };
    e("plans", "pointerdown"); e("home", "pointermove"); e("home", "pointerup"); e("spring", "pointerdown"); e("spring", "pointerup"); e("spring", "click", MouseEvent); })()`);
  await p.until("document.querySelector('.pages-side .leaf.on')?.dataset.path === 'spring'", "a press right after a drag opens its page");
  await press("notes", " .label");
  await p.until("document.querySelector('.pages-side .leaf.on')?.dataset.path === 'notes'", "a press on a name opens the page");

  // another page opened before a move is answered: the person stays there, and the list shows the move
  await p.run("window.__late = true; 1");
  await drag("last", "costs");
  await press("home", " .label");
  await p.until("document.querySelector('.pages-side .leaf.on')?.dataset.path === 'home'", "another page, before the answer");
  await p.run("window.__late = false; window.__answer(); 1");
  await p.until(`${names} === "home,plans,spring,notes,costs,last"`, "the page moved, one open elsewhere");
  await p.run("new Promise((r) => setTimeout(r, 300))");
  check("the answer leaves the person where they went", await p.run("document.querySelector('.pages-side .leaf.on')?.dataset.path") === "home");

  // a press right after a drag, before the page has had a moment: the release's click goes nowhere, the press opens its page
  const soon = await p.run(`(() => { const row = (n) => document.querySelector('.pages-side .leaf[data-path=' + n + ']'), before = row("home").classList.contains("on");
    const e = (n, t) => { const b = row(n).getBoundingClientRect(); row(n).dispatchEvent(new PointerEvent(t, { bubbles: true, cancelable: true, button: 0, pointerType: "mouse", clientX: b.x + b.width / 2, clientY: b.y + b.height / 2 })); };
    e("spring", "pointerdown"); e("home", "pointermove"); e("home", "pointermove"); e("home", "pointerup"); row("home").querySelector(".name").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    e("notes", "pointerdown"); e("notes", "pointerup"); row("notes").querySelector(".name").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); return before; })()`);
  await p.until("document.querySelector('.pages-side .leaf.on')?.dataset.path === 'notes'", "a press right after a drag");
  check("it stood on another page before", soon === true);
  await press("home", " .label");
  await p.until("document.querySelector('.pages-side .leaf.on')?.dataset.path === 'home'", "home again");

  // the rows made anew between a press and its release, as when an answer comes: the press counts, once
  const anew = async (path, part, act) => {
    const [x, y] = await p.run(place(path, part)), mouse = (type) => p.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
    await p.move(x, y); await mouse("mousePressed"); await p.run(act); await mouse("mouseReleased");
  };
  const redraw = "(() => { const t = document.querySelector('.pages-side c-tree'), r = t.querySelector('.leaf'); t.draw(); if (r.isConnected) throw new Error('the same rows'); })()";
  await anew("last", " .label", redraw);
  await p.until("document.querySelector('.pages-side .leaf.on')?.dataset.path === 'last'", "a press on a name opens the page, its row made anew meanwhile");
  const twisted = async () => p.run("document.querySelector('.pages-side .leaf[data-path=notes]').ariaExpanded"), before = await twisted();
  await anew("notes", " .twist", redraw);
  check("a folder pressed as its row is made anew turns once", await twisted() !== before, before);
  await press("notes", " .twist");
  await press("notes", " .label");
  await p.until("document.querySelector('.pages-side .leaf.on')?.dataset.path === 'notes'", "back at the page");
  check("said as the one shown", await p.run("document.querySelector('.leaf.on').ariaCurrent") === "page");
  check("what was open stays open", await p.run(names) === "home,plans,spring,notes,costs,last");
  // its name changed while it is shown, kept when the tree is drawn anew
  await p.run("document.querySelector('.pages-side c-tree').change('notes', { name: 'Ideas', mark: '💡' })");
  await press("notes", " .twist");
  check("a new name and sign stay", await p.run("document.querySelector('.leaf[data-path=notes]').textContent") === "💡Ideas" && await p.run(names) === "home,plans,spring,notes");
  await p.close();
}

async function phone() {
  const p = await opened({ width: 390, height: 844, coarse: true, scale: 2 });
  const [, , , high] = await p.run(place("home"));
  check("a row for a finger", high >= 44, high);
  await shot(p, "tree-phone");
  await p.close();
}

try { await Promise.all([mouse(), phone()]); } catch (e) { bad.push(`stopped: ${e.message}`); }
await b.close();
site.close();
for (const x of bad) console.error(`tree: ${x}`);
if (!bad.length) console.log(`tree: all ${held} held`);
process.exit(bad.length ? 1 : 0);

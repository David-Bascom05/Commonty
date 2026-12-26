// Popups and what floats beside a button (app/web/kit/popup.js, layer.js) fit
// what is in them, in a real window from a phone's size to a wide one: never
// past the window, never scrolled sideways, scrolled down only where the
// window is too low, and put right again when something in them grows.
//   node popups.mjs <app/web> <chromium> [folder for pictures]
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `window.__TAURI__ = { event: { listen: () => Promise.resolve(() => {}) }, core: { convertFileSrc: () => "photo://localhost/", invoke: (name) => name === "status"
  ? Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["mail"], settings: {} }) : new Promise(() => {}) } };`;
const TRY = `import("/kit/dom.js").then(async ({ el }) => {
  const { popup, confirmPopup } = await import("/kit/popup.js"), { open } = await import("/kit/layer.js"), { menu } = await import("/kit/menu.js");
  const frames = () => new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(d, 0))));
  const lines = (n) => Array.from({ length: n }, (_, i) => el("p", { text: "Line " + i }));
  const long = "a-name-without-one-space-".repeat(12), btn = (text) => el("button", { type: "button", className: "c-btn quiet", text });
  const table = (n) => el("table", {}, el("tr", {}, ...Array.from({ length: n }, (_, i) => el("td", { style: "white-space:nowrap;padding:4px 10px", text: "Column number " + i }))));
  const bad = [], check = (what, ok, got) => { window.__held = (window.__held ?? 0) + (ok ? 1 : 0); if (!ok) bad.push(what + (got === undefined ? "" : ": " + got)); };
  const inside = (e) => { const r = e.getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= innerWidth + .5 && r.bottom <= innerHeight + .5; };

  const POPUPS = {
    "one line": () => popup({ title: "Name", className: "small", body: lines(1) }),
    "many lines": () => popup({ title: "Name", body: lines(80), foot: [btn("Cancel"), btn("Save")] }),
    "a wide table": () => popup({ title: "Name", className: "small", body: table(5) }),
    "a long name": () => popup({ title: long, className: "small", body: lines(1) }),
    "a long name in a question": () => confirmPopup({ title: "Delete", text: "Delete " + long + "?", yes: "Delete", onyes() {} }),
    "many buttons": () => popup({ title: "Name", className: "small", body: lines(1), foot: ["Put back as it was", "Leave it for later", "Do not save", "Save and close"].map(btn) }),
  };
  for (const [what, make] of Object.entries(POPUPS)) {
    const p = make(), body = p.el.querySelector(".c-popup-body"), foot = p.el.querySelector(".c-popup-foot"), veil = p.el.parentElement, pad = 2 * parseFloat(getComputedStyle(veil).paddingLeft), high = veil.clientHeight - pad, room = veil.clientWidth - pad;
    await frames();
    check(what + ": in the window", inside(p.el));
    for (const e of [p.el, p.el.querySelector(".c-popup-head"), foot].filter(Boolean)) check(what + ": cut off at the side", e.scrollWidth <= e.clientWidth, e.className + " " + e.scrollWidth + " in " + e.clientWidth);
    // sideways only when it is as wide as it can be
    check(what + ": scrolled sideways with room beside it", body.scrollWidth <= body.clientWidth || p.el.offsetWidth >= Math.min(room, 960) - 1, body.scrollWidth + " in " + body.clientWidth);
    check(what + ": scrolled down with room under it", body.scrollHeight <= body.clientHeight || p.el.offsetHeight >= high - 1, body.scrollHeight + " in " + body.clientHeight);
    if (what === "one line") {
      check("no wider than it was for a little", p.el.offsetWidth === Math.min(440, room), p.el.offsetWidth);
      const was = p.el.offsetHeight;
      body.append(...lines(6));
      await frames();
      check("a popup grows with what comes", (p.el.offsetHeight >= high - 1 || (p.el.offsetHeight > was + 100 && body.scrollHeight <= body.clientHeight)) && inside(p.el));
    }
    p.close();
  }

  // beside a button anywhere: a list that comes later, and one that is long
  for (const [x, y] of [[10, 90], [innerWidth - 90, 90], [10, innerHeight - 40], [innerWidth - 90, innerHeight - 40], [innerWidth / 2, innerHeight / 2]]) for (const n of [3, 60]) {
    const b = el("button", { type: "button", text: "Press", style: "position:fixed;width:80px;height:30px;left:" + x + "px;top:" + y + "px" });
    document.getElementById("view").append(b);
    const panel = el("div", {}, el("p", { text: "Loading" })), close = open(panel, { anchor: b }), where = n + " lines at " + Math.round(x) + ", " + Math.round(y);
    await frames();
    panel.replaceChildren(...lines(n), table(2));
    await frames(); await frames();
    const r = panel.getBoundingClientRect(), a = b.getBoundingClientRect();
    check(where + ": in the window once it is filled", inside(panel), [r.left, r.top, r.right, r.bottom].map(Math.round).join());
    check(where + ": over the button", r.top >= a.bottom || r.bottom <= a.top);
    if (n === 60) {
      panel.scrollTop = 200;
      panel.append(el("p", { text: "One more" }));
      await frames(); await frames();
      check(where + ": scrolled back when something came", panel.scrollTop === 200, panel.scrollTop);
      check(where + ": the last line is reached", (panel.scrollTop = 1e6, panel.lastChild.getBoundingClientRect().bottom <= panel.getBoundingClientRect().bottom + 1));
    } else check(where + ": scrolled with room", panel.scrollHeight <= panel.clientHeight + 1, panel.scrollHeight + " in " + panel.clientHeight);
    close();
    menu(b, [{ label: long, onpick() {} }, { label: "Copy", hint: "Ctrl C", onpick() {} }]);
    await frames();
    check(where + ": a menu with a long name", inside(document.querySelector(".c-menu")) && document.querySelector(".c-menu").scrollWidth <= document.querySelector(".c-menu").clientWidth);
    document.querySelector(".c-menu").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    b.remove();
  }
  return { bad, held: window.__held };
})`;

const [web, chromium, pictures] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const bad = [];
let held = 0;
await Promise.all([[1280, 800], [1920, 1080], [900, 600], [390, 844], [844, 390]].map(async ([width, height]) => {
  const size = `${width}x${height}`;
  try {
    const p = await page(b, { width, height, coarse: Math.min(width, height) < 500, still: true, script: `window.__errors = []; addEventListener("error", (e) => window.__errors.push(e.message)); ${APP}` });
    await p.open(site.url);
    await p.until("document.querySelector('#view')?.childElementCount > 0", "the app's first screen");
    const r = await p.run(TRY);
    held += r.held;
    bad.push(...r.bad.map((x) => `${size}, ${x}`));
    if (pictures) {
      await mkdir(pictures, { recursive: true });
      await p.run(`import("/kit/popup.js").then(({ popup }) => { popup({ title: "Name", className: "small", body: Object.assign(document.createElement("table"), { innerHTML: "<tr>" + "<td style='white-space:nowrap;padding:4px 10px'>Column number</td>".repeat(5) }) }); })`);
      await writeFile(join(pictures, `${size}.png`), await p.shot());
    }
    // placed inside its own size's observer, a panel is told of as an error
    const said = await p.run("window.__errors.join(', ')");
    held++;
    if (said) bad.push(`${size}, the page said: ${said}`);
    await p.close();
  } catch (e) { bad.push(`${size}, stopped: ${e.message}`); }
}));
await b.close();
site.close();
for (const x of bad) console.error(`popups: ${x}`);
if (!bad.length) console.log(`popups: all ${held} held`);
process.exit(bad.length ? 1 : 0);

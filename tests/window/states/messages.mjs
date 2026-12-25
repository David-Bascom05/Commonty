// The messages at the foot of the window (kit/toast.js) with a dialog open, in
// a real window of each size: they lie over nothing of the dialog, whichever
// comes first, and are back at the foot when it closes.
//   node messages.mjs <app/web> <chromium>
import { browser, page, serve } from "../corner.mjs";

const APP = `window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name) => name === "status"
  ? Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["mail"], settings: {} }) : new Promise(() => {}) } };`;
const LONG = "The disk does not answer, and what was typed is kept until it does: look at its cable, then try again";
const rows = (n) => `Array.from({ length: ${n} }, () => el("button", { text: "A row" }))`;
// each dialog as its screen makes it: the kit's, long and short, and the apps' own
const DIALOGS = {
  long: `popup({ title: "New issue", body: el("div", {}, ...${rows(60)}), foot: [el("button", { className: "c-btn", text: "Create" })] }).el`,
  short: `popup({ title: "Move?", className: "small", body: "Really?", foot: [el("button", { className: "c-btn", text: "Move" })] }).el`,
  music: `put("music", el("div", { className: "mu-page" }, el("div", { className: "mu-modal", role: "dialog", ariaModal: "true" }, el("div", { className: "mu-modal-card" }, el("div", { className: "mu-modal-head" }, el("button", { text: "Close" })), el("div", { className: "mu-modal-body" }, ...${rows(40)}), el("button", { text: "Add" }))))).querySelector(".mu-modal-card")`,
  movies: `put("movies", el("div", { className: "mv-ribbon-wrap mv-layer" }, el("div", { className: "mv-veil" }), el("section", { className: "mv-title", role: "dialog", ariaModal: "true" }, ...${rows(40)}))).querySelector(".mv-title")`,
  games: `put("games", el("div", { className: "games-page" }, el("div", { className: "ribbon", role: "dialog", ariaModal: "true" }, el("div", { className: "open" }, el("div", { className: "actions" }, ...${rows(3)}))))).querySelector(".ribbon")`,
};

const [web, chromium] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium), failed = [];
let looked = 0;
for (const [width, height] of [[1440, 900], [1280, 720], [640, 480], [390, 844]]) {
  const p = await page(b, { width, height, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  for (const [name, dialog] of Object.entries(DIALOGS)) for (const first of ["message", "dialog"]) {
    const said = await p.run(`(async () => {
      const { el } = await import("./kit/dom.js"), { popup } = await import("./kit/popup.js"), { toast, clear } = await import("./kit/toast.js");
      const put = (app, e) => { const css = el("link", { rel: "stylesheet", href: "screens/" + app + "/" + app + ".css" }); document.head.append(css); document.getElementById("view").replaceChildren(e); return e; };
      const rest = () => new Promise((r) => setTimeout(r, 150)), place = document.querySelector(".c-toasts");
      const tell = () => { toast("HM-1 made"); toast("HM-2 made"); toast(${JSON.stringify(LONG)}, { tone: "error" }); };
      const wrong = [];
      if (${first === "message"}) tell();
      const box = ${dialog};
      await rest();
      if (${first === "dialog"}) { tell(); await rest(); }
      const t = place.lastElementChild.getBoundingClientRect(), d = box.getBoundingClientRect();
      if (t.left < d.right && t.right > d.left && t.top < d.bottom && t.bottom > d.top) wrong.push("the message " + [t.top, t.bottom].map(Math.round) + " lies over the dialog " + [d.top, d.bottom].map(Math.round));
      if (t.top < 0 || t.bottom > innerHeight || t.height < 30) wrong.push("the message is out of the window: " + [t.top, t.bottom].map(Math.round));
      if (d.height < 80 || d.bottom > innerHeight + 1) wrong.push("the dialog has no room: " + [d.top, d.bottom].map(Math.round));
      for (const r of [...document.getElementById("view").children]) if (r.contains(box)) r.remove();
      await rest();
      if (innerHeight - place.getBoundingClientRect().bottom > 40) wrong.push("the messages stay up after the dialog closed");
      clear();
      await rest();
      return wrong;
    })()`);
    looked++;
    for (const w of said) failed.push(`${name}, the ${first} first, ${width}x${height}: ${w}`);
  }
  await p.close();
}
await b.close();
site.close();
for (const f of failed) console.error(f);
console.log(`${looked} dialogs looked at, ${failed.length} faults`);
process.exit(failed.length ? 1 : 0);

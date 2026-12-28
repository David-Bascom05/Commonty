// Files in a real window (tests/window/look.mjs).
//   node states/files.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full", some = (l) => (full() ? l : []);
  const deep = "Work/Reports of the whole house/2026/A folder with a rather long name of its own";
  const address = "https://links.example.org/#AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyAh";
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["files"], settings: {}, account: { username: "ann" },
      filesFolder: { path: "/home/ann/Commonty", mounted: full(), problem: window.__mode === "empty" ? "not-empty" : null } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    files: (a) => ({ list: { things: some([{ name: deep + "/report.pdf", size: 1.2e6, time: now - 9e5 }, { name: "Work/notes.txt", size: 300, time: now - 90 },
      { name: "a-file-with-a-very-long-name-that-has-no-space-in-it-at-all-and-goes-on-for-ever-and-ever.tar.gz", size: 5e9, time: now },
      ...Array.from({ length: window.__many ?? 0 }, (_, i) => ({ name: "z" + i + ".txt", size: 9, time: now }))]), folders: some(["Empty/"]), apps: [] },
      uploads: { active: false, paused: false, count: full() ? 1 : 0, done: 0, total: 9, sent: 0, left: null, asks: 0,
        items: some([{ id: 1, name: "Work/a film.mp4", size: 9, sent: 0, state: "failed", why: "The file could not be read: Permission denied (os error 13), and more words than a phone is wide" }]) },
      trash: some([{ name: deep + "/old list.txt", version: "a.1", size: 20, time: now - 60 }]) })[a.do],
    links: (a) => a.do === "on" ? { on: !window.__nosite, any: full() } : ((window.__asked ??= []).push(a), window.__set ||= a.do === "set", window.__late -= 1, { made: a.do === "make" ? "2" : null, links: some([
      { id: "1", app: "files", from: [deep + "/"], title: "A folder with a rather long name of its own", files: 1234, size: 5e9, until: now + 9e6, password: "abcd-efgh-jkmn-pqrs", adds: true, added: { count: 12, broken: 2, folder: "Added by link/A folder with a rather long name of its own", full: false, most: 2e10, failed: null }, state: "ready", address, sent: 0, of: 0, failed: null, opens: true, holds: true },
      { id: "2", app: "files", from: ["Work/notes.txt"], title: "notes.txt", files: 1, size: 300, until: 0, password: null, state: "sending", address, sent: 100, of: 300, failed: "the links site: Connection refused (os error 111), and more words than a phone is wide", opens: true, holds: !(window.__set && window.__late > 0) },
      { id: "3", app: "files", from: ["old.pdf"], title: "old.pdf", files: 1, size: 9, until: 0, password: null, state: "ending", address, sent: 0, of: 0, failed: null }]) }),
    open_thing: () => (full() ? { text: "Some words\\nand more", size: 20 } : { text: null, size: 123456 }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (["files", "links", "open_thing"].includes(name)) {
      if (window.__mode === "refused") return Promise.reject("the disk does not answer");
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
const refused = [[why, true], ["Try again", true]];
const deep = "Work/Reports of the whole house/2026/A folder with a rather long name of its own";
await look({
  app: APP,
  views: [
    ["files", "files", {}, "", { full: [["Work", true]], empty: [["No files yet", true]], refused: [["No files yet", false], ...refused, ["My files", true]], waiting: [["No files yet", false], ["My files", true]] }],
    ["grid", "files", {}, "import('./screens/files/files.js').then((m) => m.files.look({ grid: true }))", { full: [["Work", true]], refused }],
    ["folder", "files", { folder: deep }, "import('./screens/files/files.js').then((m) => m.files.look({ grid: false }))", { full: [["report.pdf", true]], empty: [["Empty folder", true]], refused: [["Empty folder", false], ...refused] }],
    ["trash", "files", { view: "trash" }, "", { full: [["old list.txt", true]], empty: [["Trash is empty", true]], refused: [["Trash is empty", false], ...refused], waiting: [["Trash is empty", false]] }],
    ["file", "file", { name: "Work/notes.txt" }, "", { full: [["Some words", true]], empty: [["Text", true]], refused: [["notes.txt", true], ...refused] }],
    ["settings", "filesSettings"],
    ["links", "links", {}, "", { full: [["password", true], ["12 files added", true], ["2 files did not arrive whole", true], ["Waiting", true], ["Ending", true]], empty: [["No links", true]], refused: [["No links", false], ...refused, ["Links", true]], waiting: [["No links", false], ["Links", true]] }],
    ["link", "links", {}, "setTimeout(() => document.querySelector('.links c-iconbutton button')?.click(), 60)", { full: [["Anyone with this link", true], ["End date", true], ["Others may add files", true], ["Only you see what they add", true], ["Open folder", true], ["End link", true]] }],
    ["link ends", "links", {}, "setTimeout(() => [...document.querySelectorAll('.links .act')].find((b) => b.textContent === 'End')?.click(), 60)", { full: [["Nobody can open it from then on", true]] }],
  ],
  // the way back stands where nothing could be read, and Try again asks again
  also: async (p, mode) => {
    if (mode === "full") {
      // what is chosen right after Copy link is asked of the app, with nothing told of it elsewhere
      const told = await p.run(`Promise.all([import("./app.js"), import("./shared/links.js")]).then(async ([a, l]) => { const wait = () => new Promise((r) => setTimeout(r, 200));
        const press = (words) => [...document.querySelectorAll(".c-popup-foot button")].findLast((b) => b.textContent.trim() === words).click();
        a.go("files"); l.linksWith(a); window.__asked = []; await l.linkPopup("files", ["Work/notes.txt"]); await wait();
        window.__late = 3; for (const n of [1, 2]) document.querySelectorAll(".lk-switch c-toggle button")[n].click(); press("Save"); await wait();
        const words = () => document.body.innerText, early = !words().includes("Saved") && words().includes("until then it opens as it did"); await new Promise((r) => setTimeout(r, 1800));
        const after = words().includes("Saved") && !document.querySelector(".lk-popup");
        await l.linkPopup("files", ["Work/notes.txt"]); await wait(); press("End link"); await wait(); press("End link"); await wait();
        const set = window.__asked.find((x) => x.do === "set"); return [set?.id, /^([a-z2-9]{4}-){3}[a-z2-9]{4}$/.test(set?.password), window.__asked.find((x) => x.do === "end")?.id, early, after, set?.adds].join(); })`);
      if (told !== "2,true,2,true,true,true") return [`Save and End link after Copy link asked the app for: ${told}`];
      // with no links site that answers, nothing offers a link
      const offers = await p.run(`import("./app.js").then(async (m) => { const wait = () => new Promise((r) => setTimeout(r, 300)), out = [];
        for (const none of [true, false]) { window.__nosite = none; m.go("home"); m.go("files", { folder: "Work" }); await wait(); m.go("files", { folder: "Work" }); await wait();
          document.querySelector(".fs-body [data-id]").click(); await wait(); out.push(Boolean(document.querySelector('[aria-label="Copy link"], [label="Copy link"]'))); }
        return out.join(); })`);
      if (offers !== "false,true") return [`Copy link with no site, and with one: ${offers}`];
      // scrolled to its end, the list leaves its last row clear of Monty
      const under = await p.run(`import("./app.js").then(async (m) => { const wait = () => new Promise((r) => setTimeout(r, 300)); window.__many = 60; document.documentElement.classList.add("monty-out");
        const out = []; for (const grid of [false, true]) { (await import("./screens/files/files.js")).files.look({ grid }); m.go("files", { view: "trash" }); await wait(); m.go("files", {}); await wait();
          const body = document.querySelector(".fs-body"), page = document.scrollingElement; for (let i = 0; i < 5; i += 1) { body.scrollTop = body.scrollHeight; page.scrollTop = page.scrollHeight; await wait(); }
          const last = [...document.querySelectorAll(".fs-body [role=option]")].at(-1); if (!last || innerHeight - last.getBoundingClientRect().bottom < 80) out.push(grid ? "grid" : "list"); }
        (await import("./screens/files/files.js")).files.look({ grid: false }); window.__many = 0; return out.join(); })`);
      if (under) return [`the last file lies under Monty: ${under}`];
      const over = await p.run(`import("./app.js").then((m) => { m.go("files", { view: "trash" }); return new Promise((r) => setTimeout(r, 300)); }).then(() => {
        const row = document.querySelector(".fs-row"), words = row.querySelector(".nm").getBoundingClientRect(), button = row.querySelector(".fs-small").getBoundingClientRect();
        return words.right > button.left; })`);
      // however long the reason, what is done about it can be reached
      const off = await p.run(`import("./app.js").then((m) => { m.go("files", { folder: "Work" }); return new Promise((r) => setTimeout(r, 300)); }).then(() => {
        const ask = document.querySelector(".fs-ask"); return !ask || ask.lastElementChild.getBoundingClientRect().right > innerWidth; })`);
      // on a phone the box is behind a button: that is what he points at
      const points = await p.run(`Promise.all([import("./app.js"), import("./kit/monty.js")]).then(([a, m]) => { a.go("files");
        const e = m.findControl(document, "files.search"), r = e?.getBoundingClientRect();
        return Boolean(e) && r.width > 20 && e.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); })`);
      return [...(over ? ["Put back lies over the name in Trash"] : []), ...(off ? ["a failed upload's buttons are off the page"] : []), ...(points ? [] : ["Monty has no search to point at"])];
    }
    if (mode !== "refused") return [];
    const wrong = [], wait = "new Promise((r) => setTimeout(r, 300))", read = "document.querySelector('#view').innerText";
    const go = (screen, params) => p.run(`import("./app.js").then((m) => { m.go("${screen}", ${JSON.stringify(params)}); return ${wait}; })`);
    await go("file", { name: "Work/notes.txt" });
    await p.run(`document.querySelector('.fv-bar [aria-label=Back]')?.click(); ${wait}`);
    if (!(await p.run("Boolean(document.querySelector('.fs c-sidebar'))"))) wrong.push("no way back from a file that could not be read");
    await go("files", { folder: "Work" });
    await p.run(`window.__mode = 'full'; document.querySelector('.fs-body c-empty c-button button')?.click(); ${wait}`);
    if (!(await p.run(read)).includes("notes.txt")) wrong.push("Try again did not show the files");
    await p.run("window.__mode = 'refused'");
    await go("file", { name: "Work/notes.txt" });
    await p.run(`window.__mode = 'full'; document.querySelector('.fv-stage c-empty c-button button')?.click(); ${wait}`);
    if (!(await p.run(read)).includes("Some words")) wrong.push("Try again did not show the file");
    return wrong;
  },
});

// Files in a real window (tests/window/look.mjs).
//   node states/files.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full", some = (l) => (full() ? l : []);
  const deep = "Work/Reports of the whole house/2026/A folder with a rather long name of its own";
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["files"], settings: {}, account: { username: "ann" },
      filesFolder: { path: "/home/ann/Commonty", mounted: full(), problem: window.__mode === "empty" ? "not-empty" : null } }),
    apps: () => ({ apps: {}, running: {} }), org: (a) => (window.__space && a.do === "spaces" ? { current: "x", spaces: [{ id: null, title: "ann", sections: ["files"] }, { id: "x", title: "acme", sections: ["files"] }] } : []),
    files: (a) => (a.do === "list" && window.__space ? { list: { folders: [], things: [{ namespace: "aa", name: "plan.txt", size: 20, time: now - 90 }, { namespace: "bb", name: "plan.txt", size: 30, time: now - 80 }, { name: "tickets.txt", size: 9, time: now, unsent: true }] } } : { list: { things: some([{ name: deep + "/report.pdf", size: 1.2e6, time: now - 9e5 }, { name: "Work/notes.txt", size: 300, time: now - 90 },
      { name: "a-file-with-a-very-long-name-that-has-no-space-in-it-at-all-and-goes-on-for-ever-and-ever.tar.gz", size: 5e9, time: now },
      ...Array.from({ length: window.__many ?? 0 }, (_, i) => ({ name: "z" + i + ".txt", size: 9, time: now }))]), folders: some(["Empty/"]), apps: [] },
      uploads: { active: false, paused: false, count: full() ? 1 : 0, done: 0, total: 9, sent: 0, left: null, asks: full() ? 2 : 0,
        items: some([{ id: 1, name: "Work/a film.mp4", size: 9, sent: 0, state: "failed", why: "The file could not be read: Permission denied (os error 13), and more words than a phone is wide" }]),
        down: { active: false, count: 2, done: 1, sent: 0, total: 9, missing: full() ? 1 : 0, failed: some([{ name: "Work/letter.eml", why: "The disk is full (os error 28), and more words than a phone is wide" }]) } },
      trash: some([{ name: deep + "/old list.txt", version: "a.1", size: 20, time: now - 60 }]),
      folders: { folders: some([{ name: "A folder of scans with a rather long name of its own", at: 0 }]), running: false, done: 0, total: 0, last: full() ? now - 90 : 0, lastSent: 2, failed: some(["tax-2026-with-a-long-name-and-no-space-in-it-at-all.pdf: The file could not be read: Permission denied (os error 13)"]) } })[a.do],
    here: (a) => (a.do === "size" ? { bytes: 9, have: 0, room: 99, fits: true } : { things: some([{ app: "files", id: "Work/", title: "Work", files: 2, bytes: 1300, have: 300, gone: false }]), lately: 0, waits: { why: "nothing" }, busy: true }),
    open_thing: () => (full() ? { text: "Some words\\nand more", size: 20 } : { text: null, size: 123456 }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "open_thing") window.__opened?.push(args.namespace);
    if (["files", "open_thing"].includes(name)) {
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
    ["file", "file", { name: "Work/notes.txt" }, "", { full: [["Some words", true]], empty: [["Text", true]], refused: [["notes.txt", true], ["Try again", true]] }],
    ["blend", "file", { name: "Work/model.blend", size: 148e6 }, "", { empty: [["File, 148.0 MB", true]] }],
    ["mail", "file", { name: "Work/letter.eml", size: 12e3 }, "", { full: [["Mail, 12.0 KB", true], ["Not saved", true]] }],
    ["settings", "filesSettings", {}, "", { full: [["A folder of scans", true], ["1 not added", true]], empty: [["No folders yet", true]] }],
  ],
  // what is kept says so beside its name; and a file that no box gives now is
  // said to be that, not broken
  // the way back stands where nothing could be read, and Try again asks again
  also: async (p, mode) => {
    if (mode === "refused") {
      const said = await p.run(`import("./app.js").then((m) => { m.go("file", { name: "Work/notes.txt" }); return new Promise((r) => setTimeout(r, 400)); }).then(() => document.querySelector(".fv-other")?.textContent ?? "")`);
      if (!said.includes("Not on this device") || !said.includes("Try again")) return ["a file that is not here says: " + said];
    }
    if (mode === "full") {
      // a shared space: what is not sent yet says so; two items' files of one
      // name are two rows, and the one pressed is the one opened, by its id
      const space = await p.run(`Promise.all([import("./app.js"), import("./space.js"), import("./screens/files/store.js")]).then(async ([m, s, store]) => { const wait = () => new Promise((r) => setTimeout(r, 300)); window.__opened = [];
        window.__space = true; Object.assign(m.status, { organisations: true }); await s.loadSpaces(); m.go("files", {}); await store.read(); await wait();
        const rows = [...document.querySelectorAll(".fs-row")], said = rows.map((r) => r.querySelector(".when").textContent === "Not sent yet").join();
        rows.find((r) => r.dataset.id === "bb/plan.txt")?.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); await wait();
        window.__space = false; await s.pickSpace(null); await wait(); return [rows.length, said, window.__opened.join()].join(" "); })`);
      if (space !== "3 false,false,true bb") return [`a shared space shows: ${space}`];
      const marks = await p.run(`import("./app.js").then((m) => { m.go("files", {}); return new Promise((r) => setTimeout(r, 300)); }).then(() => [...document.querySelectorAll(".fs-row")].map((r) => r.querySelector(".c-here")?.ariaLabel ?? "").join())`);
      if (marks.replaceAll(",", "") !== "Coming to this device") return ["what is kept is marked: " + marks];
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
      const over2 = await p.run(`(() => { const words = document.querySelector(".fs-sending b")?.getBoundingClientRect(), first = document.querySelector(".fs-sending .fs-small")?.getBoundingClientRect();
        return !words || !first || (words.right > first.left && words.bottom > first.top); })()`);
      // on a phone the box is behind a button: that is what he points at
      const points = await p.run(`Promise.all([import("./app.js"), import("./kit/monty.js")]).then(([a, m]) => { a.go("files");
        const e = m.findControl(document, "files.search"), r = e?.getBoundingClientRect();
        return Boolean(e) && r.width > 20 && e.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); })`);
      return [...(over ? ["Put back lies over the name in Trash"] : []), ...(off ? ["a failed upload's buttons are off the page"] : []), ...(over2 ? ["the names taken lie under their buttons"] : []), ...(points ? [] : ["Monty has no search to point at"])];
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

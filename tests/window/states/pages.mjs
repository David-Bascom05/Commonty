// Pages in a real window, over made-up answers: a page of words with a photo
// and a file still to be chosen, a table and its rows, the list beside them,
// Deleted and Share, filled, empty, refused and not answered yet, at a
// desktop's, a small laptop's and a phone's size.
//   node states/pages.mjs <app/web> <chromium> [folder for pictures]
import { writeFile } from "node:fs/promises";
import { look } from "../look.mjs";

const APP = `(() => {
  const long = "A page with a name far too long for the side of the window it stands in";
  const tree = [["w", "Welcome", "page"], ["l", long, "page"], ["d", "Trips", "database"]].map(([id, title, kind]) => ({ id, title, icon: "", kind, parent: null, section: "private" }));
  const columns = [{ id: "name", name: "Name", type: "text" }, { id: "n", name: "Nights", type: "number" }, { id: "done", name: "Booked", type: "checkbox" }];
  const rows = [["r1", "Lisbon", 4, true], ["r2", "A town with a name that goes on and on past its column", 12, false]].map(([id, name, n, done]) => ({ id, cells: { name, n, done } }));
  const asked = window.__asked = [], full = () => window.__mode === "full";
  let stars = [];
  const answers = {
    open: () => ({ behind: null, deleted: full() ? { private: 1 } : {}, last: null, prefs: {}, problems: [], said: null, spaces: [], stars, tree: full() ? tree : [] }),
    read: (a) => ({ blocks: [{ id: "b", type: "text", text: "Some words" }, { id: "p", type: "photo" }, { id: "f", type: "file" }], drawn: 1, icon: "", title: tree.find((n) => n.id === a.page)?.title ?? "" }),
    db_read: (a) => ({ columns, rows: rows.filter((r) => !a.find || r.cells.name.toLowerCase().includes(a.find.toLowerCase())), views: [{ id: "v", name: "All", type: "table" }, { id: "x", name: "Booked", type: "table" }], view: a.view ?? "v", options: {}, forms: [], deleted: 1 }),
    // (how many were taken: without it they are sent again without end)
    edit: (a) => ({ done: a.edits.length }),
    comment_list: () => ({ threads: [] }),
    deleted: () => ({ pages: [{ id: "g", title: "An old plan", icon: "", days: 3, at: 1.76e9 }] }), star: (a) => { stars = a.on ? [a.page] : []; return { stars }; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", version: "0.14.0", apps: ["pages"], settings: {}, uploads: { waiting: 0 }, notOnBoxes: [], account: { username: "ann", ways: [], removals: [] } });
    if (name === "list_things") return Promise.resolve([{ name: "Plans/roof.pdf" }, { name: "Plans/a-file-with-a-name-that-goes-on-and-on-and-on.pdf" }]);
    if (name !== "pages") return Promise.resolve(null);
    asked.push(args.action);
    if (window.__mode === "refused") return Promise.reject("the disk does not answer");
    if (window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? { ok: true }));
  } } };
})();`;

await look({
  app: APP,
  views: [
    ["page", "pages", { page: "w" }, "", { full: [["Choose photo", true], ["Choose file", true]] }],
    ["start", "pages", {}, "", { empty: [["New page", true], ["Import", true]], refused: [["Pages could not be read", true]], waiting: [["Loading", true]] }],
    ["table", "pages", { page: "d" }, "", { full: [["New row", true], ["Column", true], ["Deleted", true]] }],
  ],
  also: async (p, mode, width) => {
    if (mode !== "full") return [];
    const found = [], see = async (expr, what) => { try { await p.until(expr, what, 5000); return true; } catch { found.push(what); return false; } };
    const shot = async (name) => { if (process.argv[4]) await writeFile(`${process.argv[4]}/${name}-${width}.png`, await p.shot()); };
    const press = async (where, what) => { if (await see(`[...document.querySelectorAll(${JSON.stringify(where)})].some((b) => b.offsetWidth)`, `no ${what}`)) await p.run(`[...document.querySelectorAll(${JSON.stringify(where)})].find((b) => b.offsetWidth).click()`); };
    const go = (page) => p.run(`import("./app.js").then((m) => m.go("pages", { page: "${page}" }))`);
    // the search of a table asks as it is typed in, and keeps the keyboard
    await see("document.querySelectorAll('.dbtable tbody tr').length >= 2", "a table's rows are not shown");
    await p.run("(() => { const i = document.querySelector('.dbfind input'); i.focus(); i.value = 'lis'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); })()");
    await see("window.__asked.some((a) => a.do === 'db_read' && a.find === 'lis')", "what is typed over a table is not searched for");
    await see("document.querySelector('.dbfind').contains(document.activeElement) && document.querySelector('.dbfind input').value === 'lis'", "the search of a table loses the keyboard");
    // the page's corner: a favourite and back, and Share
    await go("w");
    await press(".pstar button", "star");
    await see("document.querySelector('.pstar button').ariaPressed === 'true' && document.querySelector('.pstar button').ariaLabel === 'Remove from Favourites'", "the star does not say that the page is a favourite");
    await press(".pstar button", "star");
    await see("document.querySelector('.pstar button').ariaPressed === 'false'", "the star does not let the page go");
    await shot("corner");
    // an icon is added, and is offered no longer
    await press(".ptop c-button button", "Add icon");
    await see("document.querySelector('.pages-screen .picon:not(.none)') && !document.querySelector('.ptop c-button').checkVisibility()", "Add icon adds none, or stays");
    // a file is chosen by its name, typed at once
    await press(".filecard c-button button", "Choose file");
    if (await see("document.querySelector('.pages-pop c-search input')", "no list of files")) {
      await see("document.querySelector('.pages-pop c-search').contains(document.activeElement)", "the list of files opens without the keyboard in its search");
      await p.run("(() => { const i = document.querySelector('.pages-pop c-search input'); i.value = 'roof'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); })()");
      await see("document.querySelectorAll('.pages-pop .fpick .fcard').length === 1", "the files are not searched");
      await shot("files");
      await p.run("document.querySelector('.pages-pop .fpick .fcard').click()");
      await see("document.querySelector('.filecard .fname')?.textContent === 'roof.pdf'", "the file that was picked is not on the page");
    }
    if (width > 720) {
      await press(".ptrash button", "Deleted");
      await see("document.querySelector('.pages-pop .pgonerow c-button button')?.ariaLabel === 'Put back An old plan'", "a deleted page cannot be put back");
      await shot("deleted");
      // the row's own buttons stay in the row
      await see("[...document.querySelectorAll('.pages-side .leaf')].every((l) => [...l.querySelectorAll('.ptadd button')].every((b) => b.getBoundingClientRect().height <= l.getBoundingClientRect().height))", "a row's buttons are higher than the row");
    }
    return found;
  },
});

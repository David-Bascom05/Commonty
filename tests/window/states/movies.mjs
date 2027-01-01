// Movies in a real window, over made-up answers: the library, a film's and a
// show's own window, Add to Movies and Downloads, filled, empty, refused and
// not answered yet, at a desktop's, a small laptop's and a phone's size.
//   node states/movies.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), long = "The Assassination of Jesse James by the Coward Robert Ford";
  const film = (id, name, more) => ({ id, name, kind: "film", year: 1963, size: 2.1e9, listed: false, ...more }), show = { id: "s", name: "Pioneer One", kind: "show", year: 2010, count: 6, size: 3e9 };
  const video = (id, more) => ({ id, size: 2.1e9, ms: 6780000, quality: "1080p", ...more });
  const stopped = video("v1", { place: { started: true, at: 1500, of: 6780, device: "a-laptop-with-a-long-name" } });
  const episodes = [1, 2, 3, 4, 5, 6].map((n) => video("e" + n, { season: n < 4 ? 1 : 2, episode: n, name: "Episode " + n, overview: "What happens in it, in a line or two that goes on for a while.", ms: 2000000 }));
  const films = { f: film("f", "Charade", { overview: "Romance and suspense ensue in Paris as a woman is pursued by several men who want a fortune her murdered husband had stolen." }), g: film("g", long) };
  const full = { token: "t", titles: { ...films, s: show }, continuing: [{ title: "f", video: stopped }], recent: ["s", "g", "f"], shows: ["s"], films: ["f", "g"], listed: [], next: { s: episodes[0] }, film: { f: stopped, g: video("v2") },
    downloads: { videos: {}, autoRemove: false, ahead: 2 }, space: { shared: false, ready: true, write: true } };
  const empty = { ...full, titles: {}, continuing: [], recent: [], shows: [], films: [], next: {}, film: {} };
  const library = () => window.__mode === "full" ? full : empty;
  const asked = window.__asked = [];
  const answers = {
    open: library, refresh: library, title: (a) => a.id === "s" ? { title: show, videos: episodes, seasons: [1, 2], next: "e1", apart: ["e1", "e2"].map((id) => ({ id, file: id + ".mkv" })) } : { title: films[a.id], videos: [full.film[a.id]], next: full.film[a.id].id },
    downloads: () => ({ videos: [], bytes: 0 }), importState: () => ({ running: false, plan: [] }),
    importPick: () => ({ running: false, plan: [{ at: 0, name: "Sintel", year: 2010, kind: "film", files: [{ name: "Sintel.2010.1080p.mkv", size: 1.1e9 }] }, { at: 1, name: "A show", year: null, kind: "show", files: [{ name: "a.mkv", season: 1, size: 1e9 }, { name: "b.mkv", season: 2, size: 1e9 }] }] }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    const a = args?.action ?? {};
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", version: "0.14.0", apps: ["movies"], settings: {}, uploads: { waiting: 0 }, notOnBoxes: [], account: { username: "ann", ways: [], removals: [] } });
    if (name === "here") return Promise.resolve(a.do === "list" ? { things: window.__mode === "full" ? [{ app: "movies", id: "f/g", title: long, have: 2.1e9, size: 2.1e9, state: "here" }] : [], lately: [], waits: null, busy: false } : a.do === "size" ? { size: 2.1e9 } : null);
    if (name !== "movies") return Promise.resolve(null);
    asked.push(a);
    if (window.__mode === "refused") return Promise.reject("the disk does not answer");
    if (window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[a.do]?.(a) ?? null));
  } } };
})();`;

const press = (words, where = "") => `[...document.querySelectorAll("${where} button")].find((x) => x.textContent.trim() === "${words}")?.click(); await new Promise((r) => setTimeout(r, 300));`;
// what was opened over the library before is closed first
const shut = "document.querySelector('.c-popup-x')?.click(); document.querySelector('.mv-t-close button')?.click();";
await look({
  app: APP,
  views: [
    ["library", "movies", { tab: "all" }, "", { full: [["Continue watching", true], ["Resume", true], ["Start over", true]], refused: [["the disk does not answer", true]] }],
    ["shows", "movies", {}, press("Shows", "c-tabs"), { full: [["Pioneer One", true], ["Charade", false]] }],
    ["import", "movies", { tab: "all" }, `${press("Import", ".mv-head")} ${press("Choose files", ".mv-drop")}`, { full: [["Add 2 titles", true]], empty: [["Add 2 titles", true]] }],
    ["downloads", "movies", { tab: "all" }, `${shut} ${press("Downloads", ".mv-head")}`, { full: [["How many", false], ["Remove a download once watched", true]] }],
  ],
  // a title's own window, which lies over the library and is no popup of the kit's
  also: async (p, mode, width) => {
    if (mode !== "full") return [];
    const found = [], see = async (expr, what) => { try { await p.until(expr, what, 4000); } catch { found.push(what); } };
    const open = async (id) => {
      await p.run(`${shut} import("./app.js").then((m) => m.go("movies", { tab: "all" }))`);
      await p.settled();
      await p.run(`document.querySelector('.mv-card[data-id="${id}"]').click()`);
      await see("document.querySelector('.mv-t-actions .mv-t-play button')", `${id} does not open`);
      await see("document.activeElement?.closest('.mv-t-play')", `${id} opens without the keyboard on its first button`);
      await p.settled();
      const out = await p.run(`(() => { const box = document.querySelector(".mv-title").getBoundingClientRect(), all = [...document.querySelectorAll(".mv-t-actions > *, .mv-t-close")].map((e) => [e.textContent || e.className, e.getBoundingClientRect()]).filter(([, r]) => r.width);
        const over = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1;
        return [...all.filter(([, r]) => r.left < box.left || r.right > box.right).map(([n]) => n + " runs out of the title's window"), ...all.flatMap(([n, a], i) => all.slice(i + 1).filter(([, b]) => over(a, b)).map(([m]) => n + " lies over " + m)),
          ...(new Set(all.filter(([n]) => !n.includes("mv-t-close")).map(([, r]) => Math.round(r.height))).size > 1 ? ["the title's buttons are not of one height: " + all.map(([n, r]) => n + " " + Math.round(r.height)).join(", ")] : [])]; })()`);
      found.push(...out.map((w) => `${id}: ${w}`));
      const { writeFile } = await import("node:fs/promises");
      if (process.argv[4]) await writeFile(`${process.argv[4]}/title-${id}-${width}.png`, await p.shot());
    };
    await open("f");
    await see("document.querySelector('.mv-t-play').textContent === 'Resume at 25:00'", "a film that was stopped does not say where it goes on");
    await open("s");
    await see("[...document.querySelectorAll('.mv-t-actions button')].some((b) => b.textContent === 'Put these episodes together')", "episodes that came apart cannot be put together");
    await p.run("document.querySelector('.mv-t-close button').click()");
    await see("!document.querySelector('.mv-title') && !document.querySelector('.mv-main').inert", "the title's window does not close");
    // what the person typed and ticked is what is added
    await p.run(`(async () => { ${press("Import", ".mv-head")} ${press("Choose files", ".mv-drop")} })()`);
    await see("document.querySelectorAll('.mv-import li').length === 2", "what was picked is not listed");
    await p.run("(() => { const li = document.querySelectorAll('.mv-import li'), n = li[0].querySelector('c-field input'); n.value = 'Sintel, the film'; n.dispatchEvent(new Event('input', { bubbles: true })); li[1].querySelector('c-check input').click(); })()");
    await see("[...document.querySelectorAll('.mv-pop .c-popup-foot button')].some((b) => b.textContent === 'Add 1 film' && !b.disabled)", "the button does not count what is ticked");
    await p.run(`(async () => { ${press("Add 1 film", ".mv-pop .c-popup-foot")} })()`);
    const sent = await p.run("JSON.stringify(window.__asked.find((a) => a.do === 'importRun')?.titles)");
    if (sent !== '[{"at":0,"name":"Sintel, the film","year":2010,"skip":false},{"at":1,"name":"A show","year":null,"skip":true}]') found.push(`added: ${sent}`);
    return found;
  },
});

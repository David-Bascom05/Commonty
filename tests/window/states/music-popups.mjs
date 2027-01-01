// Music's popups and its menu of speakers, in a real window: each opened as a
// person does, filled in by the keyboard, and what is asked of the app then
//   node states/music-popups.mjs <app/web> <chromium> [folder for pictures]
import { writeFile } from "node:fs/promises";
import { browser, page, serve } from "../corner.mjs";

const APP = `(() => {
  window.__asked = []; window.__wrong = null;
  const feed = (n) => ({ feed: "https://" + n + ".example/feed", title: n, author: "Ann", episodes: [], image: null });
  const kept = { podcasts: [], servers: [] };
  const answers = {
    open: () => ({ token: "t", songs: [{ id: "s1", title: "Ferry", artist: "Ann", album: "Boats", albumId: "a1", ms: 200000, genre: "" }], albums: [{ id: "a1", title: "Boats", artist: "Ann", tracks: ["s1"], ms: 200000 }],
      artists: [{ id: "r1", name: "Ann", tracks: ["s1"], albums: ["a1"] }], playlists: [], folders: [], free: [], trash: [], genres: [], liked: [], player: null, import: null }),
    podcasts: () => ({ feeds: kept.podcasts }), servers: () => ({ servers: kept.servers }),
    outputs: () => new Promise((r) => { window.__found = (found) => r({ found }); }), castStart: () => ({}), castStop: () => ({}),
    serverAdd: () => { if (window.__wrong) throw window.__wrong; kept.servers = [{ id: "v1", name: "Attic" }]; return { id: "v1" }; },
    serverBrowse: () => ({ albums: [], songs: [] }), archiveSearch: () => ({ items: [] }),
    playlistPick: () => ({ text: "list", name: "Road" }),
    podcastList: () => ({ feeds: [feed("Boats"), feed("Trains")] }), podcastSearch: () => ({ found: [feed("Harbour")] }), podcastFollow: (a) => { kept.podcasts.push(feed(a.url.slice(8).split(".")[0])); return { feed: a.url }; },
    podcastShow: () => feed("Harbour"),
    playlistRead: () => ({ name: "Road", lines: [{ title: "Ferry", artist: "Ann", match: { id: "s1", title: "Ferry", by: "Ann", sure: 980 } }, { title: "A song that is not here, with a long name to it", artist: "Nobody", match: null }] }),
    playlistSave: () => ({ id: "p1" }), prefs: () => ({ songs: 1, trash: 0 }), listening: () => ({ plays: [] }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: async (name, args) => {
    if (name === "status") return { setUp: true, unlocked: true, username: "ann", version: "0.14.0", apps: ["music"], settings: {}, uploads: { waiting: 0 }, notOnBoxes: [], account: { username: "ann", ways: [], removals: [] } };
    if (name !== "music") return null;
    window.__asked.push(args.action);
    return structuredClone(await answers[args.action.do]?.(args.action) ?? null);
  } } };
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
const found = [];
await Promise.all([[1280, 800], [390, 844]].map(async ([width, height]) => {
  const p = await page(b, { width, height, script: APP });
  const not = (what) => found.push(`${width}x${height}: ${what}`);
  const see = async (expr, what) => { try { await p.until(expr, what, 4000); return true; } catch { not(what); return false; } };
  const shot = async (name) => { if (pictures) await writeFile(`${pictures}/${name}-${width}.png`, await p.shot()); };
  const type = (label, text, enter = false) => p.run(`(() => { const f = [...document.querySelectorAll(".c-popup c-field, .mu-podcast c-field")].find((x) => x.label.includes(${JSON.stringify(label)}));
    f.input.focus(); f.input.value = ${JSON.stringify(text)}; f.input.dispatchEvent(new InputEvent("input", { bubbles: true }));
    if (${enter}) f.input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); })()`);
  const press = (text) => p.run(`(() => { const b = [...document.querySelectorAll(".c-popup button, .c-menu button")].find((x) => x.textContent.trim() === ${JSON.stringify(text)}); if (!b) return false; b.click(); return true; })()`);
  // all of it in the window, nothing beside its box
  const fits = (what) => see(`(() => { const e = document.querySelector(".c-popup, .c-menu"), r = e?.getBoundingClientRect(); return r && r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight
    && [...e.querySelectorAll("*")].every((x) => x.scrollWidth <= x.clientWidth + 1 || !x.clientWidth || getComputedStyle(x).overflow !== "visible" || getComputedStyle(x).display === "inline"); })()`, `${what} is not whole in the window`);
  const add = async (item, title) => {
    await p.run(`import("./app.js").then((m) => m.go("music", { view: { kind: "home" } }))`);
    // a phone has it in the library, the last of its tabs
    if (width < 700) { await see(`document.querySelector(".mu-tabs button")?.offsetWidth`, "no tabs on a phone"); await p.run(`[...document.querySelectorAll(".mu-tabs button")].at(-1).click()`); }
    await see(`[...document.querySelectorAll(".mu-add")].some((b) => b.offsetWidth)`, "no way to add music");
    await p.run(`[...document.querySelectorAll(".mu-add")].find((b) => b.offsetWidth).click()`);
    await see(`[...document.querySelectorAll(".c-menu button")].some((b) => b.textContent.startsWith(${JSON.stringify(item)}))`, `no "${item}" in its menu`);
    await p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.startsWith(${JSON.stringify(item)})).click()`);
    if (title) { await see(`document.querySelector(".c-popup h2")?.textContent === ${JSON.stringify(title)} && document.querySelector(".c-popup").contains(document.activeElement)`, `"${title}" does not open with the focus in it`); await fits(title); }
  };
  const asked = (does) => p.run(`JSON.stringify(window.__asked.filter((a) => a.do === ${JSON.stringify(does)}).at(-1) ?? null)`).then(JSON.parse);

  await p.open(site.url);
  await see(`document.querySelector(".home-page .app")`, "Home does not open");

  // a server: what is wrong stays beside the address, and Enter sends it
  await add("Add a server", "Add a server");
  await p.run(`window.__wrong = "The server did not take the password"; true`);
  await type("Address", "https://music.example"); await type("Account", "ann"); await type("Password", "walnut", true);
  await see(`document.querySelector(".c-popup c-notice")?.textContent.includes("did not take the password")`, "a refused server is not said in its popup");
  await shot("server");
  await p.run(`window.__wrong = null; true`);
  if (!await press("Add")) not("no Add in Add a server");
  await see(`!document.querySelector(".c-popup") && document.querySelector(".mu-podcast h1")?.textContent === "Attic"`, "an added server does not open");
  const sent = await asked("serverAdd");
  if (sent?.base !== "https://music.example" || sent.user !== "ann" || sent.password !== "walnut") not(`a server is added with ${JSON.stringify(Object.keys(sent ?? {}))}`);
  await type("Search Attic", "boats", true);
  await see(`window.__asked.some((a) => a.do === "serverBrowse" && a.query === "boats")`, "Enter does not search a server");
  await see(`(() => { const f = document.querySelector(".mu-podcast .mu-find").getBoundingClientRect(), p = document.querySelector(".mu-podcast").getBoundingClientRect(); return f.width > 200 && f.left >= p.left && f.right <= p.right; })()`, "the search runs out of its page");
  await shot("search");

  // a podcast: found by name, and several from a list
  await add("Follow a podcast", "Follow a podcast");
  await type("search by name", "harbour", true);
  await see(`document.querySelector(".c-popup c-listitem")?.textContent.includes("Harbour")`, "a podcast is not found by its name");
  await shot("podcast");
  await p.run(`document.querySelector(".c-popup c-listitem").click()`);
  await see(`!document.querySelector(".c-popup") && window.__asked.some((a) => a.do === "podcastFollow" && a.url === "https://Harbour.example/feed")`, "a podcast that was found is not followed");
  await add("Follow a podcast", "Follow a podcast");
  await press("Choose an OPML file…");
  await see(`document.querySelectorAll(".c-popup c-check").length === 2`, "a list's podcasts are not shown");
  await p.run(`document.querySelector(".c-popup c-check input").click()`);
  await fits("a list of podcasts"); await shot("podcasts");
  await press("Follow the chosen");
  await see(`!document.querySelector(".c-popup")`, "the popup stays after a list was followed");
  const urls = await p.run(`window.__asked.filter((a) => a.do === "podcastFollow").map((a) => a.url).join()`);
  if (urls !== "https://Harbour.example/feed,https://Trains.example/feed") not(`followed from a list: ${urls}`);

  // a playlist from outside, looked over and saved
  await add("Import a playlist", "Import a playlist");
  await shot("import");
  await press("Choose a file…");
  await see(`document.querySelectorAll(".c-popup c-check").length === 2 && document.querySelector(".c-popup c-field").value === "Road"`, "a playlist that was read is not shown with its name");
  if (await p.run(`[...document.querySelectorAll(".c-popup c-check")].map((c) => c.checked + " " + c.disabled).join()`) !== "true undefined,false true" && await p.run(`[...document.querySelectorAll(".c-popup c-check input")].map((c) => c.checked + " " + c.disabled).join()`) !== "true false,false true") not("a song that is not here can be ticked");
  await fits("a playlist looked over"); await shot("review");
  await press("Back");
  await see(`document.querySelector(".c-popup textarea")?.value === "list"`, "Back loses what was read");
  await press("Read");
  await see(`document.querySelectorAll(".c-popup c-check").length === 2`, "Read does not read");
  await press("Save playlist");
  await see(`!document.querySelector(".c-popup")`, "the popup stays after the playlist was saved");
  const saved = await asked("playlistSave");
  if (saved?.name !== "Road" || saved.tracks.join() !== "s1") not(`saved: ${JSON.stringify(saved)}`);

  // the speakers: found after the menu opened, and never opened again once it was closed
  const out = `[...document.querySelectorAll(".mu-out, [aria-label='Where it plays']")].find((b) => b.offsetWidth)`;
  if (await p.run(`Boolean(${out})`)) {
    const speakers = `[...document.querySelectorAll(".c-menu button, .c-menu .group")].map((x) => x.textContent).join()`;
    await p.run(`(${out}).click()`);
    await see(`${speakers} === "This device,Looking for speakers…"`, "the speakers' menu does not open at once");
    await p.run(`window.__found([{ id: "k", name: "Kitchen", sonos: true }]); true`);
    await see(`${speakers} === "This device,Kitchen (Sonos)"`, "a found speaker is not in the menu");
    await fits("the speakers' menu"); await shot("speakers");
    await press("Kitchen (Sonos)");
    await see(`window.__asked.some((a) => a.do === "castStart" && a.id === "k") && !document.querySelector(".c-menu") && document.querySelector(".mu-castto")?.textContent === "Kitchen"`, "a speaker is not played on");
    await p.run(`[...document.querySelectorAll("[aria-label='Plays on Kitchen']")].find((b) => b.offsetWidth).click()`);
    await see(`${speakers} === "This device,Looking for speakers…"`, "the speakers' menu does not open again");
    await p.run(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); window.__found([]); true`);
    await new Promise((r) => setTimeout(r, 200));
    if (await p.run(`Boolean(document.querySelector(".c-menu"))`)) not("the speakers' menu came back after it was closed");
  } else if (width > 800) not("no button for where it plays");
  const wrong = await p.run("JSON.stringify(window.__errors ?? [])");
  if (wrong !== "[]") not(`the page said ${wrong}`);
}));
for (const f of found) console.error(`NOT SO: ${f}`);
if (!found.length) console.log("Music's popups and speakers, on a wide window and a phone: 0 faults");
process.exit(found.length ? 1 : 0);

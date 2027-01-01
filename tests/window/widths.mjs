// Every app's settings, Commonty's own and the other pages that were a narrow
// strip, in a real window: what they hold reaches across the window at each
// width, sections lie side by side where two fit, nothing lies over anything
// else or runs out of it, and a section that grows under the pointer sends no
// other to the other column (app/web/kit/sections.js).
// A call a page makes that the made-up app has no answer to is a fault with
// the call's name, so an answer comes with the call and not after it.
//   node widths.mjs <app/web> <chromium> [folder for pictures, or --quick: one width]
// The app's own page with made-up answers; nothing is asked of any network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000);
  const box = (k, more) => ({ key: k.repeat(16), lifecycle: "active", owner: "ann", seen: now - 60, ...more });
  const team = { id: "t", name: "Eng", prefix: "ENG", rung: "owner", estimates: "points", cycleWeeks: 2, cycleStart: "2026-01-05", archiveMonths: 6, guestIssues: true, private: false, workload: true,
    statuses: ["Triage", "Backlog", "To do", "In progress", "In review", "Done", "Cancelled"].map((name, i) => ({ id: "s" + i, name, kind: "backlog", wip: null })),
    labels: ["Bug", "Feature", "Docs"].map((name) => ({ id: name, name, color: "" })), issueTemplates: [{ id: "i", name: "Fault", title: "Broken: " }], templates: [], fields: [{ id: "f", name: "Area", kind: "text", options: [] }],
    roles: [{ name: "Member", rung: "write", limits: ["triage"] }, { name: "Guest", rung: "guest", limits: [] }], people: [], members: [], projects: [], cycles: [], calendar: { week: 31, holidays: ["2026-12-25"] } };
  const org = { id: "o", title: "Bakery", kind: "work", role: "owner", owners: ["ann"], mine: [], can: { add: true, teams: true, configure: true, leave: true }, settings: { storage: "owners", leaving: "stay" },
    people: [{ key: "1", username: "ann", me: true, role: "owner", teams: [] }, { key: "2", username: "bo", role: "member", teams: ["Ovens"], canChange: true, canRemove: true, roles: [], grants: [] }],
    teams: [{ id: "1", name: "Ovens", people: [{ username: "bo" }], grants: [], canChange: true }] };
  // what the app answers to each call the pages make. One it has no words for is a
  // fault that names it: the page would get another answer here than in the app
  const only = (known, said) => (a) => (known.includes(a.do) ? said : undefined);
  const answers = {
    manage: (a) => ({ tvs: { tvs: [{ id: "1", name: "Living room", albums: [] }] } })[a.do],
    status: () => ({ setUp: true, unlocked: true, needsPin: false, keyStore: "the TPM", version: "1.0", username: "ann", mailDomain: "example.com", organisations: true,
      signIn: ["recovery", "password", "securityKey", "nativePasskey"], developer: true, lockPreviews: true, homesShort: 0,
      settings: { background: true, autostart: true, idleMinutes: 15, cacheMb: 200, crashReports: true, crashAlways: true, developer: true },
      apps: ["mail", "files", "photos", "movies", "music", "pages", "git", "games", "computers", "projects", "passwords", "dictation", "translate"], uploads: { waiting: 0, error: null }, notOnBoxes: [],
      filesFolder: { path: "/home/ann/Commonty", mounted: true, problem: null },
      account: { username: "ann", admin: true, vouched: true, deviceChangesLeft: 10, removals: [], ways: [{ key: "1", kind: "device", name: "Laptop", thisDevice: true }, { key: "2", kind: "passkey", name: "Phone" }, { key: "3", kind: "password", name: "password" }] } }),
    agent: only(["state"], { on: true, left: [], services: ["Git", "Files", "Mail"].map((label) => ({ name: label.toLowerCase(), label, on: true, app: true })), programs: [{ key: "1", name: "kitty", path: "/usr/bin/kitty", services: ["Git"], last: now - 120, allowed: true }] }),
    my_boxes: () => [{ id: "1", name: "Living room", up: true }, { id: "2", name: "Cellar", up: false }],
    storage_usage: () => ({ used: 4e9, limit: 189e9 }),
    control: (a) => ({ joined: [box("a1b2"), box("c3d4")], adminBoxes: { published: true, boxes: [box("a1b2")] }, adminBoxesKept: null })[a.do],
    admin: (a) => ({ members: [{ name: "ann", key: "1", owner: true, me: true }, { name: "bo", key: "2" }], invites: [{ key: "1", email: "bo@example.com", sent: now }] })[a.do],
    monty: (a) => ({ face: { tucked: true }, untuck: null, state: { on: true }, memory_list: { on: true, notes: [{ id: 1, text: "Short answers" }] } })[a.do],
    network: (a) => ({ home: { boxes: [{ key: "a1b2".repeat(16), name: "Living room", waiting: false, on: [{ mac: "00:11:32:00:00:09", title: "Attic printer", kind: "printer", ports: [631, 9100], waiting: false, address: "attic-printer.ann.internal" }] }], asking: false },
      wayOuts: { offered: true, up: true, now: null, asking: false, boxes: [{ key: "a1b2".repeat(16), name: "Living room", on: true, devices: 1, today: 3.2e8 }, { key: "c3d4".repeat(16), name: "Cellar", on: false, devices: 0, today: 0 }] },
      status: { system: false, systemOffered: true, forwards: [{ local: 41001, name: "db.blog.internal", port: 5432, state: "up" }], networks: [{ label: "ann", kind: "member", me: "laptop.ann", v6: "fd7a::1", v4: "100.64.0.2", joined: "app", nodes: [{ name: "desktop.ann.internal", hosted: false, v6: "fd7a::2", v4: "100.64.0.3", connected: true }, { name: "db.blog.internal", hosted: true, v6: "fd7a::3", v4: null, connected: false }] }] } })[a.do],
    nas: only(["all"], { all: [{ key: "5e".repeat(32), name: "Attic", code: "5e5e 5e5e 5e5e 5e5e", folders: ["films", "scans"], open: ["films"], up: true, version: "0.1.0", asking: false }, { key: "7a".repeat(32), name: "Workshop", code: "7a7a 7a7a 7a7a 7a7a", folders: ["backups"], open: [], up: false, version: null, asking: false }], kinds: [{ kind: "synology", user: "1026:100" }], saving: [] }),
    buckets: only(["list"], { address: "http://127.0.0.1:41731", buckets: ["my-backups", "website"], public: {}, waiting: [], not_sent: null }),
    mail: (a) => ({ groups: [{ id: "g1", name: "Book club", people: ["bo"] }], sendWaiting: null, aliases: [{ name: "shopping.ab2c", on: true }, { name: "bank.p4x9", on: false }], list: { folders: [], addresses: ["ann"], entries: [] }, rules: [],
      signature: { text: "Ann", copies: [] }, oldState: { running: false, new: 0 }, openedSize: { size: 48.3e6 } })[a.do],
    movies: (a) => ({ downloads: { videos: [], bytes: 0 }, trashed: { titles: [] }, open: { downloads: { videos: {} }, subtitles: {} } })[a.do],
    music: (a) => ({ prefs: { songs: 1204, trash: 0, folders: true }, sound: { fade: 0, fadeMost: 12, on: false, bands: Array(10).fill(0), hz: [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000], most: 120 },
      subsonic: { supported: true, on: false }, foldersView: { folders: [{ name: "Bandcamp", at: 0 }], running: false, last: now, lastSent: 12, failed: [], done: 0, total: 0 } })[a.do],
    pages: only(["prefs_read", "reminders"], {}), notices: only(["screen", "pressed"], null), people: only(["count", "servers"], null), opened_note: () => null, opened_code: () => null, here: only(["list", "size"], null), apps: () => ({ apps: {}, running: {} }),
    dictation: (a) => ({ level: null, state: { account: { clean_up: true, clean_up_chinese: false, history: "month", modes: [{ app: "Terminal", mode: "code" }, { app: "KeePassXC", never: true }] }, device: { hotkey: "Ctrl+Alt+Space", languages: [] },
      vocabulary: { words: [{ text: "Commonty" }], corrections: [{ heard: "come on tea", written: "Commonty" }] }, apps: [{ app: "Firefox", key: "firefox", lines: true }] }, status: { hotkey: "on" }, models: { models: [] } })[a.do],
    ai: (a) => ({ models: { models: ["Model one"], named: {} }, chats: { chats: [], projects: [] }, state: { settings: { on: true, things: {} }, monty: {}, boxes: [], chatgpt: {}, endpoint: { offered: true, port: 41733 },
      keys: [{ id: "1", name: "Anthropic", providerName: "Anthropic", last4: "a1b2" }], apps: [{ id: "1", name: "Editor", lastUsed: now }],
      local: { offered: true, suits: "s", getting: null, models: [{ id: "s", name: "Small model", size: 5e9, got: 5e9, ready: true, licence: "Apache 2.0" }, { id: "l", name: "Large model", size: 2e10, got: 0, licence: "Apache 2.0" }] } } })[a.do],
    translate: only(["state"], { models: { here: 3.5e6 }, choices: { faster: false }, voice: { can: true } }),
    org: (a) => (a.do === "read" ? org : a.do === "spaces" ? [] : a.do === "list" ? [{ id: "o", title: "Bakery", kind: "work", role: "owner" }, { id: "p", title: "Home", kind: "family", role: "owner" }] : undefined),
    projects: (a) => ({ aside: { teams: [] }, home: { me: "ann", unread: 0, mine: 0, favourites: [], teams: [{ id: "t", name: "Eng", prefix: "ENG", rung: "owner", triage: 0, views: [] }] }, team, gitFollow: { pushed: true, review: true, merged: false },
      notifySettings: { kinds: ["assigned", "mentioned", "comments", "status"].map((kind) => ({ kind, reach: "inbox" })), muted: [], off: [], teams: [{ id: "t", name: "Eng", projects: [] }] } })[a.do],
    passwords: only(["status", "emergency"], { available: true, defaultWait: 7, requests: [{ grant: "1", grantee: "bo", at: now * 1000 }], grants: [{ id: "1", grantee: "bo", waitDays: 7 }], on: true, open: true, setUp: true, supported: true, running: true, minutes: 60, icons: true, fingerprintAvailable: true, address: "https://127.0.0.1:1", waiting: [["1", "Desktop"]], signedIn: [["1", "Desktop", "Laptop"]], stores: [{ name: "Firefox", trust: { state: "trusted" } }] }),
    git: (a) => ({ ...Object.fromEntries(["about", "actions", "branches", "caches", "commits", "environments", "images", "issues", "notifications", "packages", "readme", "refresh", "releases", "runs", "tags", "tree", "watch"].map((call) => [call, {}])), repo: { name: "blog", public: false, defaultBranch: "main", description: "" }, repos: [], secrets: [{ name: "TOKEN", branches: [], workflows: [] }], onFailure: { onFailure: "default" }, rulesets: { sets: [{ name: "Main", tags: false, include: ["main"], enforcement: "active" }] } })[a.do],
    api_keys: only(["list"], { buckets: ["my-backups", "website"], repos: ["blog"], made: null, keys: [{ id: "K", name: "Backups", made: now, ends: 1.9e9, lastUsed: null, repos: null, buckets: { names: ["my-backups"], reach: 1, under: ["*"], asks: true, actions: ["bucket.read", "bucket.add", "bucket.overwrite", "bucket.delete"] } },
      { id: "L", name: "Build server", made: now, ends: 1.9e9, lastUsed: now, buckets: { names: ["website"], reach: 1, under: ["*"], asks: false, actions: ["bucket.read", "bucket.add"] }, repos: { names: ["blog"], reach: 1, under: ["*"], asks: false, actions: ["repo.fetch", "repo.push"] } }] }),
    photos: (a) => ({ open: null, mapStatus: { ok: true }, session: { token: "t" }, trashKept: { days: 30 }, backupView: { folders: [{ name: "Pictures", at: 0 }], running: false, last: now, lastSent: 3, failed: [], done: 0, total: 0 } })[a.do],
    computers: (a) => ({ now: null, list: { computers: [{ id: "c1", name: "dev", cores: 4, memory: 8, disk: 64, image: "nixos", box: "home2", ours: false, stage: "ready", state: "running", net: "x" }, { id: "c2", name: "build", cores: 2, memory: 4, disk: 32, image: "nixos", box: "home", ours: true, stage: "ready", state: "stopped", net: "x" }], images: [], nows: {}, room: null },
      access: { key: "SHA256:abc", opened: {} }, allowance: { takes: [{ kind: "computer", id: "c1", name: "dev", cores: 4, memory: 8 }], free: { cores: 2, memory: 4 } } })[a.do],
    games: (a) => ({ servers: { mine: [], invited: [] }, server: { id: "g", name: "midgard", game: "valheim", address: "midgard.ann.internal", port: 2456, state: { state: "stopped", label: "stopped", tone: "grey" }, can: { settings: true, startStop: true, delete: true }, settings: {}, autoStopMins: 30, backupMins: 60, needs: { memory_mib: 4096 }, chips: {} } })[a.do],
  };
  window.__errors = [];
  window.__unknown = new Set();
  window.addEventListener("error", (e) => window.__errors.push(e.message));
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    const action = args?.action ?? {}, said = answers[name]?.(action);
    if (said === undefined) window.__unknown.add(name + (action.do ? " " + action.do : ""));
    return Promise.resolve(structuredClone(said ?? null));
  } } };
})();`;

const settings = (tab, more = {}) => ({ name: `Settings, ${tab}`, screen: "settings", params: { tab, ...more }, room: ".settings > .page", ready: ".settings .page > :nth-child(2)" });
const PAGES = [
  ...["account", "apps", "admin", "storage", "hardware", "monty", "device", "network", "keys", "orgs", "developer"].map((t) => settings(t)),
  { ...settings("orgs", { org: "o" }), name: "Settings, an organisation", ready: ".org-tab > section" },
  { name: "Projects, for me", screen: "projects", params: { place: { kind: "settings" } }, room: ".pj-notify-cols", ready: ".pj-notify-cols" },
  { name: "Projects, a team", screen: "projects", params: { place: { kind: "settings", team: "t" } }, room: ".pj-settings", ready: ".pj-settings .pj-wip" },
  { name: "Passwords", screen: "passwordsSettings", params: {}, room: ".pw-set", ready: ".pw-set section" },
  ...["apps", "import", "emergency"].map((of) => ({ name: `Passwords, ${of}`, screen: "passwordsSettings", params: { page: of }, room: ".pw-set", ready: ".pw-set section" })),
  ...["files", "mail", "movies", "music", "pages", "dictation", "translate"].map((app) => ({ name: `${app}' own settings`, screen: `${app}Settings`, params: {}, room: "c-settings > .page", ready: `c-settings[data-app=${app}] c-row` })),
  { name: "AI", screen: "aiSettings", params: {}, room: ".ai-set c-sections", ready: ".ai-set section" },
  { name: "Photos", screen: "photoSettings", params: {}, room: ".ph-main", ready: ".ph-set c-row c-button" },
  ...["new", "access", "allowance"].map((tab) => ({ name: `Computers, ${tab}`, screen: "computersSettings", params: { tab }, room: ".cp-set > .page", ready: ".cp-sects .card" })),
  ...["general", "access"].map((tab) => ({ name: `A computer, ${tab}`, screen: "computerSettings", params: { id: "c1", tab }, room: ".cp-set > .page", ready: ".cp-sects .card" })),
  ...["general", "access", "rules", "actions", "keys", "notifications", "danger"].map((s) => ({ name: `Git, a repository, ${s}`, screen: "git", params: { to: `/ann/blog/settings${s === "general" ? "" : `/${s}`}` }, room: ".settings-page", ready: ".settings-page h1" })),
  { name: "Git, a new issue", other: true, screen: "git", params: { to: "/ann/blog/issues/new" }, room: ".repo-main", ready: ".talk-form" },
  { name: "Games, a server", other: true, screen: "gameServer", params: { id: "g", tab: "settings" }, room: ".games-page", ready: ".gsection .c-fields" },
];
const SIZES = [[1180, 900], [1280, 800], [1440, 900], [1920, 1080], [2560, 1440], [390, 844]];

// what is wrong with the page as it stands, in words. The room is what the
// page has inside its padding, a menu beside it left out
const WRONG = (room, wide, same) => `(() => {
  const found = [], root = document.querySelector(${JSON.stringify(room)}), css = getComputedStyle(root), at = root.getBoundingClientRect();
  const left = at.left + parseFloat(css.paddingLeft), right = at.left + root.clientLeft + root.clientWidth - parseFloat(css.paddingRight), room = right - left;
  if (document.documentElement.scrollWidth > innerWidth) found.push("wider than the window");
  const boxes = [...root.querySelectorAll("section, .card, form, .gsection, .rows")].filter((e) => e.checkVisibility() && e.offsetHeight);
  const rects = boxes.map((e) => e.getBoundingClientRect());
  if (!boxes.length) return [...found, "nothing on it"];
  if (rects.some((r) => r.right > right + 1 || r.left < left - 1)) found.push("a part runs out of the page");
  const from = Math.min(...rects.map((r) => r.left)), to = Math.max(...rects.map((r) => r.right));
  if (from - left > room * 0.02 || right - to > room * 0.02) found.push("it takes " + Math.round((to - from) / room * 100) + " % of its room");
  if (${wide} && room < innerWidth * 0.6) found.push("its room is " + Math.round(room) + " of " + innerWidth);
  for (const s of root.querySelectorAll("c-sections")) {
    const parts = [...s.children].filter((c) => c.offsetHeight), all = parts.map((c) => c.getBoundingClientRect());
    all.forEach((a, i) => all.slice(i + 1).forEach((b) => {
      if (Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1) found.push("two sections lie over each other");
    }));
    const beside = parts.filter((c) => c.localName === "section" && !c.classList.contains("wide"));
    const next = beside.some((c) => beside.includes(c.nextElementSibling));
    const columns = new Set(beside.map((c) => Math.round(c.getBoundingClientRect().left))).size;
    if (next && s.clientWidth >= 992 && columns !== 2) found.push("its sections are in " + columns + " column");
    if (s.clientWidth < 992 && columns > 1) found.push("two columns in " + s.clientWidth + " px");
    if (columns === 1 && all.some((r, i) => i && r.top < all[i - 1].bottom - 1)) found.push("its sections are out of order");
  }
  // what changes a row stands at its end: nothing is left empty after it
  for (const a of root.querySelectorAll("c-row > .acts")) {
    if (!a.offsetHeight) continue;
    const row = a.parentElement, end = row.getBoundingClientRect().right - parseFloat(getComputedStyle(row).paddingRight), last = a.lastElementChild.getBoundingClientRect().right;
    if (!a.querySelector(".ask") && end - last > 2) found.push(Math.round(end - last) + " px left empty beside " + JSON.stringify(row.querySelector(".title")?.textContent ?? row.textContent.slice(0, 30)));
  }
  // every app's settings look the same: a title stands over its card, a row
  // reaches from one side of the card to the other, is as high and as far
  // in as the next app's, and what changes it stands at its end
  if (${same}) {
    for (const h of root.querySelectorAll(".card h2, .card h1")) if (h.offsetHeight) found.push("a title inside its card: " + h.textContent);
    for (const row of root.querySelectorAll("c-row, .setting, .pj-set-row, .pj-notify-row")) {
      if (!row.offsetHeight) continue;
      const r = row.getBoundingClientRect(), look = getComputedStyle(row), card = row.closest(".card"), c = card?.getBoundingClientRect(), what = JSON.stringify(row.textContent.trim().slice(0, 30));
      if (!card) { found.push("a row in no card: " + what); continue; }
      if (r.left - c.left > 2 || c.right - r.right > 2) found.push("a row set in by " + Math.round(r.left - c.left) + " px: " + what);
      if (r.height < 67 || ![16, 20].includes(parseFloat(look.paddingLeft))) found.push("a row " + Math.round(r.height) + " px high, its words " + look.paddingLeft + " in: " + what);
      const last = [...row.querySelectorAll(":scope > :not(.said, .saved, .ask, p)")].filter((e) => e.offsetWidth).at(-1), end = r.right - parseFloat(look.paddingRight);
      if (last && !last.matches(".name") && row.localName !== "c-row" && end - last.getBoundingClientRect().right > 2) found.push(Math.round(end - last.getBoundingClientRect().right) + " px left empty beside " + what);
    }
  }
  // a fault the app tells is one here too: the answers above are whole
  for (const t of document.querySelectorAll(".c-toast")) { found.push("it says: " + t.innerText.split("\\n")[0]); t.remove(); }
  return [...found, ...window.__errors.splice(0)];
})()`;

const [web, chromium, how] = process.argv.slice(2);
const quick = how === "--quick", pictures = quick ? null : how;
if (pictures) await mkdir(pictures, { recursive: true });
const failed = [];
let looked = 0;
const site = await serve(web), b = await browser(chromium);
// the calls made since that the made-up app has no answer to
const known = async (p, what) => {
  for (const call of await p.run("(() => { const all = [...window.__unknown]; window.__unknown.clear(); return all; })()")) failed.push(`${what}: it asks "${call}", which the made-up app does not know: give \`answers\` in tests/window/widths.mjs what the app says to it`);
};
const open = async (p, { screen, params, ready }, what) => {
  await p.run(`window.__went = import("./app.js").then((m) => m.go(${JSON.stringify(screen)}, ${JSON.stringify(params)}))`);
  await p.until(`document.querySelector(${JSON.stringify(ready)})`, what);
  // drawn, and what its answers made taller placed again
  await p.rest();
};
// The settings page itself (app/web/kit/settings.js): the list, the search,
// back, and a page with one section alone
async function settingsPage(p, phone) {
  const hold = (ok, what) => { if (!ok) failed.push(`the settings page${phone ? " on a phone" : ""}: ${what}`); };
  const type = (text) => p.run(`(() => { const i = document.querySelector("c-settings c-search input"); i.focus(); i.value = ${JSON.stringify(text)}; i.dispatchEvent(new Event("input", { bubbles: true })); })()`);
  const names = "[...document.querySelectorAll('c-settings c-sidenav .label')].map((x) => x.textContent)";
  await open(p, settings("device"), "This device");
  const sections = await p.run("document.querySelector('c-settings').sections.map((s) => [s.key, s.label, (s.find ?? []).map((f) => [f].flat()[0])])");
  if (phone) {
    hold(await p.run("!document.querySelector('c-settings > .side').checkVisibility()"), "the list shows beside an open section");
    await p.key("Escape", 27); await p.rest();
    hold(await p.run("document.querySelector('c-settings > .side').checkVisibility() && !document.querySelector('c-settings > .page').checkVisibility()"), "Esc does not go back to the list");
  } else {
    // what a search says is on a page is there, by that name
    for (const [key, label, find] of sections) {
      await open(p, settings(key), label);
      const there = await p.run("[...document.querySelectorAll('c-settings .page :is(c-row .title .text, h2, c-button button)')].filter((e) => e.checkVisibility()).map((e) => e.textContent.trim())");
      for (const f of find) hold(there.includes(f), `a search finds “${f}” in ${label}, where it is not`);
    }
    await open(p, settings("device"), "This device");
  }
  // a search: the row itself is shown, wherever it is
  await type("vpn");
  hold((await p.run(names)).join() === "Use your networks in every program", `a search for a row finds ${await p.run(names)}`);
  await p.key("Enter", 13, "\r");
  await p.until("document.querySelector('c-settings c-row.found')", "the row looked for, its button not pressed by the same key");
  hold(await p.run("document.querySelector('.found .text').textContent === 'Use your networks in every program' && document.querySelector('c-settings .page-title').textContent === 'Network' && document.activeElement === document.querySelector('.found')"), "the row looked for is not where the keyboard is");
  if (phone) { await p.run("document.activeElement.blur()"); await p.key("Escape", 27); await p.rest(); }
  await type("zzzz");
  hold(await p.run("document.querySelector('c-settings .none').checkVisibility()"), "nothing found is not said");
  await p.key("Escape", 27);
  hold((await p.run(names)).length === sections.length, "Esc in the search does not bring the list back");
  // one section alone: no list, its name and an arrow back, and Esc does the same
  await p.run(`(() => {
    const e = Object.assign(document.createElement("c-settings"), { label: "Shop settings", back: "Shop", active: "one", sections: [{ key: "one", label: "One", find: ["A"] }], body: document.createElement("c-sections") });
    window.__backs = []; e.addEventListener("back", (x) => window.__backs.push(x.detail));
    document.getElementById("view").replaceChildren(e);
  })()`);
  await p.rest();
  hold(await p.run("!document.querySelector('c-settings .side') && document.querySelector('c-settings .page-title').checkVisibility() && document.querySelector('c-settings .page-title').textContent === 'Shop settings'"), "one section alone has a list, or no name");
  await p.key("Escape", 27);
  // on a phone the arrow is the header's
  hold(await p.run("document.querySelector('c-settings .to').checkVisibility()") !== phone, "the arrow back is missing, or there twice");
  if (!phone) await p.run("document.querySelector('c-settings .to button').click()");
  hold((await p.run("window.__backs.join()")) === (phone ? "out" : "out,out"), `back from one section alone: ${await p.run("window.__backs.join()")}`);
  hold(!(await p.run("window.__errors.splice(0).join()")), "an error on the page");
}
await Promise.all((quick ? SIZES.slice(1, 2) : SIZES).map(async ([width, height]) => {
  const p = await page(b, { width, height, still: true, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  for (const at of PAGES) {
    const what = `${at.name}, ${width}x${height}`;
    try {
      await open(p, at, what);
      for (const w of await p.run(WRONG(at.room, width >= 1280, !at.other))) failed.push(`${what}: ${w}`);
    } catch (e) { failed.push(`${what}: ${e.message}`); }
    await known(p, what);
    looked++;
    if (pictures) await writeFile(join(pictures, `${at.name.replace(/[^a-z]+/gi, "-")}-${width}.png`), await p.shot());
  }
  // that check itself, once
  if (width === 1280) {
    const before = failed.length;
    await p.run(`import("./app.js").then((m) => m.invoke("mail", { action: { do: "nobody-knows" } }))`);
    await known(p, "the check");
    if (failed.splice(before).join().includes('"mail nobody-knows"') !== true) failed.push("a call the made-up app does not know goes unnoticed");
  }
  if (quick) { await p.close(); return; }
  if (width === 1440 || width === 390) try { await settingsPage(p, width === 390); } catch (e) { failed.push(`the settings page, ${width}: ${e.message}`); }
  if (width === 1920) try {
    // a section in use grows: each of the others stays in its column
    await open(p, PAGES[0], "Settings, for a section that grows");
    const columns = "[...document.querySelectorAll('c-sections > section')].map((c) => (c.getBoundingClientRect().left > 960 ? 'right' : 'left')).join()";
    const before = await p.run(columns);
    const { x, y } = await p.run("(({ x, y }) => ({ x: x + 4, y: y + 4 }))(document.querySelector('c-sections > section h2').getBoundingClientRect())");
    await p.click(x, y);
    await p.run("document.querySelector('c-sections > section').append(Object.assign(document.createElement('div'), { style: 'height: 900px' }))");
    await p.rest();
    const after = await p.run(columns);
    if (after !== before) failed.push(`a section that grew moved others: ${before} to ${after}`);
    // the same page in a window made narrow: one column, in order
    await p.send("Emulation.setDeviceMetricsOverride", { width: 1000, height: 800, deviceScaleFactor: 1, mobile: false });
    await p.until("innerWidth === 1000", "the window made narrow");
    // the page is placed in the frame after the one that tells its new size
    await p.run("new Promise((r) => { let n = 3; const next = () => (n-- ? requestAnimationFrame(next) : r()); next(); })");
    await p.rest();
    for (const w of await p.run(WRONG(PAGES[0].room, false, true))) failed.push(`Settings made narrow: ${w}`);
  } catch (e) { failed.push(`a section that grows: ${e.message}`); }
  await p.close();
}));
await b.close();
site.close();
for (const f of failed) console.error(f);
console.log(`${looked} pages looked at, ${failed.length} faults`);
process.exit(failed.length ? 1 : 0);

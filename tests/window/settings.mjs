// Every page of Settings in a real window, over made-up answers: filled,
// empty, refused and not answered yet, at a desktop's, a small laptop's and a
// phone's size. No heading stands over nothing, no page is blank, no value is
// shown as code, and nothing is cut off or lies over anything else.
//   node settings.mjs <app/web> <chromium> [folder for pictures]
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const APP = `(() => {
  window.__mode = "full";
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full";
  const some = (list) => (full() ? list : []);
  const box = (k, lifecycle, more) => ({ key: k.repeat(16), lifecycle, owner: "ann", seen: now - 60, ...more });
  const answers = {
    status: () => ({ setUp: true, unlocked: true, needsPin: true, keyStore: "the TPM", version: "1.0", username: "ann", mailDomain: "example.com",
      signIn: ["recovery", "password", "securityKey", "nativePasskey"], developer: true, lockPreviews: true, homesShort: full() ? 1 : 0,
      settings: { background: true, autostart: true, idleMinutes: 15, cacheMb: 200, crashReports: true, crashAlways: true, developer: true },
      apps: ["mail", "files", "photos", "movies", "music", "pages", "git", "games", "computers"], uploads: { waiting: full() ? 1234 : 0, error: null },
      notOnBoxes: some(["Work/A long file name of a report.pdf", "b.txt"]),
      account: { username: "ann", admin: true, vouched: true, deviceChangesLeft: 10, removals: some([{ name: "Old phone with a long name", key: "ab12".repeat(4), asker: "me", until: now + 90000, contestable: true }]),
        ways: [{ key: "1", kind: "device", name: "Laptop", thisDevice: true }, ...some([{ key: "2", kind: "passkey", name: "Phone" }, { key: "3", kind: "password", name: "password" }])] } }),
    agent: () => ({ on: true, left: [], services: ["Git", "Files", "Mail", "Photos", "Computers"].map((label, i) => ({ name: label.toLowerCase(), label, on: i < 2, app: label !== "Mail" })),
      programs: some([{ key: "1", name: "kitty", path: "/usr/bin/kitty", services: ["Git", "Files"], last: now - 120, allowed: true }]) }),
    my_boxes: () => some([{ id: "1", name: "Living room", up: true }, { id: "2", name: "A box with a fairly long name in the cellar", up: false }]),
    storage_usage: () => ({ used: 4e9, limit: 189e9 }),
    control: (a) => ({ joined: some([box("a1b2", "active"), box("c3d4", "paused", { onBattery: true, batteryPercent: 40 })]), adminBoxes: { published: full(), boxes: some([box("a1b2", "active")]) } })[a.do],
    admin: (a) => ({ members: [{ name: "ann", key: "1", owner: true, me: true }, ...some([{ name: "a-longer-member-name", key: "2", admin: true }])], invites: some([{ key: "1", email: "somebody.with.a.long.address@example.com", sent: now }]) })[a.do],
    monty: (a) => a.do === "memory_edit" && (window.__edited = a.id + ": " + a.text) ? { on: true, notes: [{ id: a.id, text: a.text }] } : (a.do === "face" ? { tucked: true } : { on: true, notes: some([{ id: 1, text: "I like short answers, with the result first", new: true }]) }),
    network: () => ({ system: false, systemOffered: true, forwards: some([{ local: 41001, name: "db.blog.internal", port: 5432, state: "up" }, { local: 41002, name: "web.blog.internal", port: 80, state: { down: "no route" } }]),
      networks: some([{ label: "ann", kind: "member", me: "laptop.ann", v6: "fd7a:115c:a1e0:ab12:4843:cd96:6258:b240", v4: "100.64.0.2", joined: "app", nodes: [{ name: "laptop", hosted: false }] }]) }),
    buckets: () => ({ keys: some([{ id: "K", name: "Backups", bucket: "my-backups", ends: 1.9e9, last_used: null, actions: ["get", "list", "put"] }]) }),
    movies: (a) => (a.do === "downloads" ? { videos: [], bytes: 0 } : { downloads: { videos: {} }, subtitles: {} }),
    music: (a) => (a.do === "prefs" ? { songs: full() ? 1204 : 0, trash: 0 } : { supported: true, on: false }),
    pages: () => ({}), apps: () => ({ apps: {}, running: {} }), org: () => [],
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (!["status", "apps", "org"].includes(name)) {
      if (window.__mode === "refused") return Promise.reject("nothing answers");
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

// what is wrong with the page as it stands, in words
const WRONG = `(() => {
  const root = document.querySelector(".settings"), found = [];
  const seen = (e) => e.checkVisibility() && e.getClientRects().length > 0;
  for (const s of root.querySelectorAll(".sect")) {
    if (seen(s) && ![...s.children].some((c) => !c.matches("h2, .sect-head") && seen(c) && (c.innerText.trim() || c.querySelector("input")))) found.push("nothing under " + (s.querySelector("h2")?.textContent ?? "a section"));
  }
  if (!root.querySelector(".page .tab, .page .sect")?.innerText.trim()) found.push("a blank page");
  for (const bad of ["[object", "undefined", "null", "NaN"]) if (root.innerText.includes(bad)) found.push("the words " + bad);
  if (document.documentElement.scrollWidth > innerWidth) found.push("wider than the window");
  const parts = [...root.querySelectorAll(".page button, .page input, .page .title .text, .page .meta, .page c-badge")].filter(seen);
  const name = (e) => JSON.stringify((e.ariaLabel || e.textContent || e.value || e.tagName).trim().slice(0, 40));
  // the lines of what is written, not the element's own box: words run past it
  const lines = (e) => { if (e.matches("button, input, c-badge")) return [e.getBoundingClientRect()]; const r = document.createRange(); r.selectNodeContents(e); return [...r.getClientRects()]; };
  const at = new Map(parts.map((e) => [e, lines(e)]));
  for (const e of parts) {
    const card = e.closest(".card")?.getBoundingClientRect();
    // a field's words scroll in it, where it is given most of its card
    const roomy = e.matches("input") && card && e.clientWidth > card.width / 2;
    if (e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== "visible" && !roomy) found.push(name(e) + " is cut off");
    if (card && at.get(e).some((r) => r.right > card.right - 8 || r.left < card.left + 8)) found.push(name(e) + " touches the edge of its card");
  }
  parts.forEach((a, i) => parts.slice(i + 1).forEach((b) => {
    if (a.contains(b) || b.contains(a)) return;
    if (at.get(a).some((p) => at.get(b).some((q) => Math.min(p.right, q.right) - Math.max(p.left, q.left) > 1 && Math.min(p.bottom, q.bottom) - Math.max(p.top, q.top) > 1))) found.push(name(a) + " lies over " + name(b));
  }));
  return found;
})()`;

const TABS = ["account", "apps", "movies", "music", "pages", "admin", "storage", "hardware", "monty", "device", "network", "programs", "developer"];
const SIZES = [[1440, 900], [1280, 720], [390, 844]];
const [web, chromium, pictures] = process.argv.slice(2);
if (pictures) await mkdir(pictures, { recursive: true });
const failed = [];
let looked = 0;
const site = await serve(web), b = await browser(chromium);
for (const [width, height] of SIZES) {
  for (const mode of ["full", "empty", "refused", "waiting"]) {
    const p = await page(b, { width, height, script: `${APP} window.__mode = "${mode}";` });
    await p.open(site.url);
    await p.until("document.querySelector('.home-page .app')", "Home");
    for (const tab of TABS) {
      const what = `${tab}, ${mode}, ${width}x${height}`;
      await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "${tab}" }); })`);
      await p.until("document.querySelector('.settings .page > :nth-child(2)')", what);
      await p.run("window.__drawn = new Promise((r) => setTimeout(r, 120))");
      for (const w of await p.run(WRONG)) failed.push(`${what}: ${w}`);
      looked++;
      if (pictures) await writeFile(join(pictures, `${tab}-${mode}-${width}.png`), await p.shot());
    }
    if (mode === "full") {
      // the switches, once the app has said which there are
      const n = await p.run("document.querySelectorAll('.developer [data-service] c-toggle').length");
      if (n !== 5) failed.push(`developer, ${width}x${height}: ${n} services, not 5`);
      // a note changed in its field is kept
      await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "monty" }); })`);
      await p.until("document.querySelector('.monty-note input')", "Monty's note");
      await p.run("(() => { const i = document.querySelector('.monty-note input'); i.value = 'Long answers'; i.dispatchEvent(new Event('change', { bubbles: true })); })()");
      const kept = await p.run("window.__edited ?? null");
      if (kept !== "1: Long answers") failed.push(`monty, ${width}x${height}: a changed note was not kept: ${kept}`);
    }
    await p.close();
  }
}
await b.close();
site.close();
for (const f of failed) console.error(f);
console.log(`${looked} pages looked at, ${failed.length} faults`);
process.exit(failed.length ? 1 : 0);

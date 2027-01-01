// Settings' pages and the pages of their own they open, in a real window
// (tests/window/look.mjs). Network, API keys and Monty have files of their own.
//   node states/settings.mjs <app/web> <chromium> [folder for pictures]
import { readdir } from "node:fs/promises";
import { join } from "node:path";
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full";
  const ways = [{ key: "1", name: "Laptop", kind: "device", thisDevice: true, vouched: true }, { key: "2", name: "Pixel", kind: "device", vouched: true }, { key: "3", name: "YubiKey", kind: "security key", vouched: true }, { key: "4", name: "", kind: "password" }];
  const removals = [{ key: "2222222222", name: "Pixel", asker: "device", by: "Laptop", until: now + 86400 }];
  window.__asked = [];
  const roles = ["guest", "member", "admin", "owner"].map((role) => ({ role, ok: true }));
  const org = { id: "o", title: "The bakery on the corner of the long street", kind: "work", role: "owner", mine: [], owners: ["ann"], settings: { storage: "owners", leaving: "stay" }, can: { add: true, teams: true, configure: true, leave: true, roles: ["guest", "member", "admin"] },
    people: [{ key: "1", username: "ann", me: true, role: "owner", teams: [], grants: [], roles }, { key: "2", username: "a-baker-with-a-long-username", role: "member", teams: ["Design"], canChange: true, canRemove: true, roles, grants: [{ service: "git", label: "Git", rung: "write", rungLabel: "Write", canTake: true, at: { service: "git" } }] }],
    teams: [{ id: "t", name: "Design", people: [{ key: "2", username: "a-baker-with-a-long-username" }], grants: [], canChange: true, canDrop: true }], rungs: { everything: 5 }, things: [] };
  const status = () => ({ setUp: true, unlocked: true, username: "ann", version: "0.14.0", mailDomain: "example.com", needsPin: true, keyStore: "the TPM", organisations: true, protects: true, developer: true, lockPreviews: !full(), signIn: ["securityKey", "nativePasskey"], apps: ["mail", "files", "git"],
    settings: { cacheMb: 200, idleMinutes: 15, autostart: true, background: true, developer: true }, uploads: { waiting: 0 }, notOnBoxes: full() ? ["Pictures/lake.jpg"] : [], homesShort: full() ? 1 : 0,
    account: { username: "ann", admin: true, vouched: true, ways: full() ? ways : ways.slice(0, 1), removals: full() ? removals : [] } });
  const box = (key, more) => ({ key, lifecycle: "active", seen: now, owner: "ann", ...more });
  const answers = {
    apps: () => ({ apps: {}, running: {} }),
    org: (a) => (a.do === "read" ? org : a.do === "list" && full() ? [{ id: "o", title: org.title, kind: "work", role: "owner" }, { id: "p", title: "Home", kind: "family", role: "owner" }] : []),
    my_boxes: () => (full() ? [{ id: "a", name: "home", up: true }, { id: "b", name: "cabin", up: false }].filter((b) => b.id !== window.__removed) : []),
    remove_box: () => { window.__removed = window.__removes; return null; },
    control: (a) => ({ joined: full() ? [box("a1b2c3d4")] : [], adminBoxesKept: null, adminBoxes: { published: false, boxes: full() ? [box("a1b2c3d4"), box("e5f6a7b8", { owner: "bo" })] : [] }, claimTicket: "/home/ann/ticket" })[a.do],
    admin: (a) => ({ members: [{ name: "ann", key: "1", owner: true, me: true }, ...(full() ? [{ name: "bo", key: "2" }] : [])], invites: full() ? [{ key: "1", email: "sam@example.com", sent: now }] : [] })[a.do],
    monty: (a) => { window.__asked.push(a); return { on: true, notes: full() ? [{ id: 1, text: "Short answers, and never more than three points in a list unless asked for more" }, { id: 2, text: "Anna is my cousin", new: true }] : [] }; },
    agent: () => ({ on: true, left: [], services: [{ name: "git", label: "Git", on: true, app: true }], programs: full() ? [{ key: "k", name: "kitty", path: "/usr/bin/kitty", services: ["Git", "Files"], last: now, allowed: true, levels: {} }] : [] }),
    storage_usage: () => ({ used: 4.1e9, limit: 189e9 }),
    manage: () => ({ recovery: "CRK1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE", check: [1, 4] }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve(status());
    if (name === "remove_box") window.__removes = args.id;
    if (["my_boxes", "control", "admin", "monty", "agent", "org", "storage_usage", "manage"].includes(name)) {
      if (window.__mode === "refused") return Promise.reject("the disk does not answer");
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const tab = (key, says, press = "") => [key, "settings", { tab: key }, press, says];
const form = (screen, says = {}, params = {}) => [screen, screen, params, "", says];

// the parts of a form stand apart: none touches the next (the recovery
// key's pages had none between them)
const TOUCH = `(() => {
  const parts = [...document.querySelectorAll(".flow .card-in :is(c-field, c-pin, c-button, c-notice, c-codebox, h1, h2, p)")].filter((e) => e.checkVisibility() && e.offsetHeight && !e.parentElement.closest("c-field, c-pin, c-button, c-notice, c-codebox"));
  const at = parts.map((e) => e.getBoundingClientRect());
  return at.slice(1).flatMap((r, i) => (r.top >= at[i].bottom - 1 && r.top - at[i].bottom < 6 ? [parts[i].localName + " touches " + parts[i + 1].localName] : []));
})()`;

const FORMS = ["addPasskey", "addKey", "password", "replaceRecovery", "askRecovery", "finishAskRecovery", "checkRecovery", "finishRecovery", "renewRecovery", "changePin", "devOn", "closeAccount"];

await look({
  app: APP,
  views: [
    tab("apps", { full: [["Your apps", true]] }),
    tab("account", { full: [["Signing in", true], ["YubiKey", true], ["Removals waiting", true]], empty: [["Set", true], ["Removals waiting", false]] }),
    tab("admin", { full: [["sam@example.com", true], ["Added by bo", true], ["Your key to see whose each box is", true]], empty: [["No boxes have joined yet", true]], refused: [["the disk does not answer", true]] }),
    tab("storage", { full: [["Protection", true], ["1 file is not on your boxes", true]], empty: [["Uploads", true], ["Protection", true], ["Shared storage protection", true]], refused: [["the disk does not answer", true]] }),
    tab("hardware", { full: [["Boxes you added to the fleet", true], ["cabin", true], ["Pause", true], ["Claim ticket for an install stick", true]], empty: [["No boxes yet", true], ["You have added no boxes to the fleet yet", true]], refused: [["the disk does not answer", true]] }),
    tab("monty", { full: [["Delete all", true]], empty: [["Nothing yet", true], ["Delete all", false]], refused: [["the disk does not answer", true], ["Nothing yet", false]], waiting: [["Nothing yet", false], ["Delete all", false]] }),
    ["montyDelete", "settings", { tab: "monty" }, "document.querySelector('.page .sect-head c-button button')?.click()", { full: [["Delete everything?", true], ["Cancel", true]] }],
    ...FORMS.map((f) => form(f)),
    // with nothing in it, a phone: it starts and keeps its apps itself
    tab("device", { full: [["Device key", true], ["the TPM", false], ["Start with the computer", true], ["Lock screen", false]], empty: [["Start with the computer", false], ["Keep running", false], ["Mail previews", true], ["Lock after", true]] }),
    form("whatsNew", { full: [["What's new", true]] }),
    form("licences", { full: [["Notices", true]] }),
    form("bugReport", { full: [["Commonty 0.14.0", true]] }),
    tab("orgs", { full: [["New family", true], ["New organisation", true]], empty: [["No families or organisations yet", true], ["New family", true], ["New organisation", true]], refused: [["the disk does not answer", true], ["Try again", true], ["New family", false]], waiting: [["Loading", true], ["New family", false]] }),
    ["org", "settings", { tab: "orgs", org: "o" }, "", { full: [["The bakery on the corner", true], ["Everyone in", true], ["When someone leaves", false], ["Loading", false]], refused: [["the disk does not answer", true]], waiting: [["Loading", true]] }],
    ["person", "settings", { tab: "orgs", org: "o", person: "2" }, "", { full: [["a-baker-with-a-long-username", true], ["Role", true]], refused: [["the disk does not answer", true]] }],
    tab("developer", { full: [["This computer", true], ["kitty", true], ["Stop", true], ["Claim ticket", false]], empty: [["No program has used Commonty yet", true]], refused: [["the disk does not answer", true]] }),
    ["decideRemoval", "decideRemoval", { key: "2222222222" }, "", { full: [["Not me", true]], empty: [["Signing in", true]] }],
  ],
  also: async (p, mode, width) => {
    if (mode !== "full") return [];
    const found = [];
    // a security key's sign stands only beside one, and an install stick's ticket
    for (const t of ["account", "admin", "storage", "hardware", "device", "network", "keys", "developer"]) {
      await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "${t}" }); })`);
      await p.rest();
      for (const w of await p.run(`[...document.querySelectorAll("#view .i-key")].map((i) => i.parentElement.textContent.trim()).filter((w) => !/^(YubiKey|Claim ticket)/.test(w))`)) found.push(`${t}: a security key's sign beside ${w}`);
    }
    for (const [screen, params] of [...[...FORMS, "whatsNew", "licences", "bugReport"].map((f) => [f, {}]), ["decideRemoval", { key: "2222222222" }]]) {
      await p.run(`import("./app.js").then((m) => { m.go("${screen}", ${JSON.stringify(params)}); })`);
      await p.until("document.querySelector('.flow .card-in')", screen);
      for (const w of await p.run(TOUCH)) found.push(`${screen}: ${w}`);
      // one way back, and it leads to Settings: the page's own, on a phone the header's arrow
      const own = await p.run("[...document.querySelectorAll('.flow .back-link')].filter((e) => e.checkVisibility()).length");
      if (own !== (width < 720 ? 0 : 1)) found.push(`${screen}: ${own} links back`);
      await p.run(width < 720 ? "window.__back()" : "document.querySelector('.flow .back-link').click()");
      await p.until("document.querySelector('c-settings')", `${screen}: Settings again`);
    }
    // a box taken off the account leaves the list, and nothing is said but that
    await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "hardware" }); })`);
    const cabin = `[...document.querySelectorAll(".page c-row")].find((r) => r.title === "cabin" && r.action === "Remove")`;
    await p.until(cabin, "the box to remove");
    await p.run(`[...(${cabin}).querySelectorAll("button")].find((b) => b.textContent.trim() === "Remove").click()`);
    await p.until(`(${cabin})?.querySelector(".ask")`, "whether to remove it");
    await p.run(`[...(${cabin}).querySelectorAll("button")].find((b) => b.textContent.trim() === "Remove").click()`);
    await p.until("window.__removes === 'b'", "the box removed");
    await p.until(`!(${cabin})`, "the list without it");
    await p.rest();
    const told = await p.run("[...document.querySelectorAll('.c-toast')].map((t) => t.textContent.trim()).join(' | ')");
    if (!told.includes("cabin removed") || /not defined|drawUsage/.test(told)) found.push(`a box removed, and said: ${told}`);
    // every licence that is shipped can be picked, and shows its words
    const shipped = (await readdir(join(process.argv[2], "licences"))).sort().join();
    await p.run(`import("./app.js").then((m) => { m.go("licences"); })`);
    await p.until("document.querySelector('.licences select')", "the licences");
    const offered = await p.run("[...document.querySelectorAll('.licences option')].map((o) => o.value).sort().join()");
    if (offered !== shipped) found.push(`the licences offered are ${offered}, those shipped ${shipped}`);
    await p.run("(() => { const s = document.querySelector('.licences select'); s.value = 'MPL-2.0.txt'; s.dispatchEvent(new Event('change', { bubbles: true })); })()");
    await p.until("document.querySelector('.licence-text').textContent.includes('Mozilla Public License')", "the licence picked");
    // the new recovery key, once the old one is typed, and its check
    await p.run(`import("./app.js").then((m) => { m.go("replaceRecovery"); })`);
    await p.until("document.querySelector('#current-recovery input')", "the recovery key's field");
    await p.run("(() => { for (const [id, v] of [['current-recovery', 'CRK1-AAAAA'], ['again', '123456']]) { const i = document.querySelector('#' + id + ' input'); i.value = v; i.dispatchEvent(new Event('input', { bubbles: true })); } document.querySelector('#current-recovery').closest('form').requestSubmit(); })()");
    await p.until("document.querySelector('.flow c-codebox')", "the new recovery key");
    for (const w of await p.run(TOUCH)) found.push(`the new recovery key: ${w}`);
    // on a computer both buttons of a member stand beside the name
    if (width === 1280) await p.resize(1024, 768);
    await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "admin" }); })`);
    await p.until("document.querySelectorAll('.page c-row .act').length > 2", "the members");
    await p.rest();
    if (width > 720) found.push(...await p.run(`[...document.querySelectorAll(".page c-row")].filter((r) => { const b = r.querySelector(".body"), a = r.querySelector(".act"); return a && a.getBoundingClientRect().top >= b.getBoundingClientRect().bottom; }).map((r) => "the buttons of " + r.querySelector(".title .text").textContent + " are under it")`));
    if (width === 1280) await p.resize(1280, 720);
    // an organisation's page has its own name for its title, once, and leads back step by step
    await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "orgs", org: "o", person: "2" }); })`);
    const title = "document.querySelector('.page h1')?.textContent", titled = (text) => p.until(`${title}?.endsWith(${JSON.stringify(text)}) && document.querySelectorAll("#view h1").length === 1`, `a page titled ${text}`);
    await titled("a-baker-with-a-long-username");
    const up = () => p.run("import('./app.js').then(() => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })))");
    await up();
    await p.until(`${title}?.includes("The bakery on the corner")`, "the organisation again");
    await up();
    await titled("Organisations");
    return found;
  },
});

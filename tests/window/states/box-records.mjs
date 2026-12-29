// Settings, Admin in a real window (tests/window/look.mjs): the account's key
// for box records as it stands, and whose the fleet's boxes are; Hardware: a
// box the control service does not have can be taken off the list
// (docs/design/box-keys.md).
//   node states/box-records.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const box = (n, owner, problem) => ({ key: String(n).repeat(64), lifecycle: "active", owner, problem });
  window.__key = { published: false, publishing: false, olderApp: window.__mode === "full" };
  window.__asked = 0;
  const control = (a) => {
    if (a.do === "publishKey") { window.__asked++; window.__key = { published: false, publishing: true, olderApp: false }; return false; }
    if (a.do === "adminBoxes") return { ...window.__key, boxes: window.__mode === "full" ? [box(1, "ann"), box(2, null, "no copy sealed to this admin")] : [] };
    if (a.do === "joined") return window.__joined;
    if (a.do === "change") { window.__changed = a; window.__joined = window.__joined.filter((b) => b.key !== a.key); return {}; }
    return null;
  };
  const mine = (n, lifecycle, seen) => ({ key: String(n).repeat(64), added: 1, lifecycle, seen });
  window.__joined = window.__mode === "full" ? [mine(1, "active", Math.floor(Date.now() / 1000)), mine(2, "gone", 0), mine(3, "unknown", 0)] : [];
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["mail"], settings: {}, account: { username: "ann", admin: true } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [], my_boxes: () => [], members: () => [], invites: () => [], control,
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "control" && window.__mode === "refused") return Promise.reject("the control service did not answer");
    if (name === "control" && window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const OLDER = "A device with an older Commonty published another key";
await look({
  app: APP,
  views: [["admin", "settings", { tab: "admin" }, "", {
    full: [[OLDER, true], ["Publish", true], ["Added by ann", true]],
    empty: [[OLDER, false], ["Publish", true], ["No boxes have joined yet", true]],
    refused: [["did not answer", true], [OLDER, false]],
  }], ["hardware", "settings", { tab: "hardware" }, "", {
    full: [["Not in the fleet", true], ["Take off", true], ["Its state could not be read", true]],
    empty: [["Take off", false]],
  }]],
  also: async (p, mode) => {
    if (mode !== "full") return [];
    const found = [];
    // only the one the service says it does not have, and asked first
    const offs = "[...document.querySelectorAll('.joined-boxes c-row button')].filter((b) => b.checkVisibility() && b.textContent.trim() === 'Take off')";
    if (await p.run(`${offs}.length`) !== 1) found.push("not one box to take off the list");
    await p.run(`${offs}[0].click()`);
    if (await p.run("Boolean(window.__changed)")) found.push("taken off without asking");
    await p.run(`${offs}.at(-1).click()`);
    await p.until("document.querySelectorAll('.joined-boxes c-row').length === 2", "taken off").catch(() => found.push("it is still on the list"));
    if (await p.run("window.__changed?.change + window.__changed?.key[0]") !== "takeOff2") found.push("another box, or another change");
    await p.run('import("./app.js").then((m) => { m.go("settings", { tab: "admin" }); })');
    await p.until("document.querySelector('.fleet-boxes c-row')", "Admin");
    const row = "[...document.querySelectorAll('c-row')].find((r) => r.textContent.includes('Your key to see whose each box is'))";
    const says = (words) => `${row}?.querySelector("c-badge")?.textContent === ${JSON.stringify(words)}`;
    // asked for once: it waits by itself, with nothing more to press
    await p.run(`[...${row}.querySelectorAll("button")].find((b) => b.textContent.trim() === "Publish").click()`);
    await p.until(says("Publishing"), "Publishing").catch(() => found.push("it does not say Publishing"));
    if (await p.run(`[...${row}.querySelectorAll("button")].some((b) => b.checkVisibility())`)) found.push("something to press while it is published");
    // published behind the page: said without opening it again
    await p.run(`window.__key = { published: true, publishing: false, olderApp: false }; window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["settings"] } }))`);
    await p.until(says("Published"), "Published").catch(() => found.push("it does not say Published once it is"));
    if (await p.run("window.__asked") !== 1) found.push("asked for more than once");
    return found;
  },
});

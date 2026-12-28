// Settings, Admin in a real window (tests/window/look.mjs): the account's key
// for box records as it stands, and whose the fleet's boxes are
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
    return null;
  };
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["mail"], settings: {}, account: { username: "ann", admin: true } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [], members: () => [], invites: () => [], control,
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
  }]],
  also: async (p, mode) => {
    if (mode !== "full") return [];
    const found = [];
    const row = "[...document.querySelectorAll('c-row')].find((r) => r.textContent.includes('Your key for box records'))";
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

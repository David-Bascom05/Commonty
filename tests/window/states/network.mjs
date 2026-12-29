// Settings, Network in a real window (tests/window/look.mjs).
//   node states/network.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const full = () => window.__mode === "full";
  const node = (name, i, more) => ({ name: name + ".internal", v6: "fd7a:115c:a1e0:ab12:4843:cd96:6258:" + i, v4: "100.64.0." + i, hosted: false, connected: false, ...more });
  const networks = [
    { label: "ann", kind: "member", me: "laptop.ann", v6: "fd7a:115c:a1e0:ab12:4843:cd96:6258:1", v4: "100.64.0.1", joined: "app", nodes: [node("desktop.ann", 2, { connected: true }), node("dev.ann", 3, { hosted: true })] },
    { label: "Bakery", kind: "org", me: "laptop.ann", v6: "fd7a:115c:a1e0:ab12:4843:cd96:7777:1", v4: null, joined: null, nodes: [node("a-computer-with-a-very-long-name-that-goes-on.bakery", 9, { v4: null, hosted: true })] },
    { label: "midgard", kind: "game", me: "laptop.ann", v6: "fd7a:115c:a1e0:ab12:4843:cd96:8888:1", v4: "100.64.9.1", joined: { system: "commonty0" }, nodes: [node("midgard.sam", 7, { hosted: true, connected: true })] },
  ];
  const forwards = [{ local: 41001, name: "db.blog.internal", port: 5432, state: "up" }, { local: 41002, name: "web.ann.internal", port: 80, state: "waiting" },
    { local: 41003, name: "old.ann.internal", port: 22, state: { down: "Another program has this port" } }];
  window.__asked = []; window.__system = false;
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["computers"], settings: {}, account: { username: "ann" }, uploads: { waiting: 0 }, notOnBoxes: [], homesShort: 0 }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    network: (a) => { if (a.do === "wayOuts") return { offered: true, up: true, now: null, boxes: full() ? [{ key: "a1", name: "attic", on: true, devices: 1, today: 1.2e9 }, { key: "a2", name: "a-box-with-a-long-name-in-the-summer-house", on: false }] : [], asking: false };
      if (a.do !== "status") window.__asked.push(a); if (a.do === "system") window.__system = a.on;
      return a.do === "forward" ? { local: 41004 } : { networks: full() ? networks : [], forwards: full() ? forwards : [], system: window.__system, systemOffered: true }; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "network") {
      if (window.__mode === "refused") return Promise.reject("the disk does not answer");
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const at = { tab: "network" };
const shut = "document.querySelectorAll('.c-popup-x').forEach((x) => x.click());";
await look({
  app: APP,
  views: [
    ["list", "settings", at, shut, { full: [["Forwarded ports", true], ["Your network", true], ["Game server", true], ["Organisation", true], ["Used by every program", true], ["commonty0", false], ["laptop.ann.internal", true], ["This device", true], ["desktop.ann.internal", true], ["Connecting", true], ["Another program has this port", true], ["fd7a:", false], ["This device's internet through attic", true], ["whoever has the internet contract there", true]],
      empty: [["No networks yet", true], ["Make a computer", true], ["Forwarded ports", false], ["Use your networks in every program", true]], refused: [["the disk does not answer", true], ["Try again", true], ["No networks yet", false]], waiting: [["No networks yet", false]] }],
    ["addresses", "settings", at, `${shut} document.querySelectorAll('.network-tab .act').forEach((b) => b.textContent === 'Addresses' && b.click())`, { full: [["100.64.0.2", true], ["commonty0", true], ["fd7a:115c:a1e0:ab12:4843:cd96:6258:3", true]] }],
    ["add", "settings", at, `${shut} [...document.querySelectorAll('.network-tab c-button button')].find((b) => b.textContent === 'Forward a port')?.click()`, { full: [["Forward a port", true], ["Port", true]] }],
    ["system", "settings", at, `${shut} document.querySelector('.network-tab c-toggle button')?.click()`, { full: [["Use your networks in every program?", true], ["Allow", true]], empty: [["Allow", true]] }],
  ],
  also: async (p, mode) => {
    if (mode !== "full") return [];
    return JSON.parse(await p.run(`(async () => { const wait = (ms = 150) => new Promise((r) => setTimeout(r, ms)), found = [], asked = () => JSON.stringify(window.__asked.splice(0));
      const same = (what, want) => { const got = asked(); if (got !== JSON.stringify(want)) found.push(what + ": asked for " + got); };
      const toggle = () => document.querySelector(".network-tab c-toggle"), press = (sel, text) => [...document.querySelectorAll(sel)].find((b) => b.textContent === text).click();
      ${shut} (await import("./app.js")).go("settings", { tab: "network" }); await wait(300); asked();
      toggle().button.click(); await wait(); press(".c-popup button", "Cancel"); await wait();
      if (toggle().checked) found.push("on after Cancel"); same("Cancel", []);
      toggle().button.click(); await wait(); press(".c-popup button", "Allow"); await wait();
      if (!toggle().checked) found.push("off after Allow"); same("Allow", [{ do: "system", on: true }]);
      toggle().button.click(); await wait(); if (toggle().checked) found.push("on after turning off"); same("off", [{ do: "system", on: false }]);
      press(".network-tab c-button button", "Forward a port"); await wait();
      const [name, port] = document.querySelectorAll(".forward-form input"), type = (i, v) => { i.value = v; i.dispatchEvent(new Event("input", { bubbles: true })); };
      type(name, " db.blog.internal "); type(port, "99999"); press(".c-popup button", "Add"); await wait(); same("a port that is none", []);
      type(port, "5432"); press(".c-popup button", "Add"); await wait(); same("Add", [{ do: "forward", name: "db.blog.internal", port: 5432 }]);
      if (document.querySelector(".forward-form")) found.push("the popup stays after Add");
      const a = () => document.querySelector(".network-tab .act"); a().click(); await wait(); if (!document.querySelector(".network-tab .at")) found.push("no addresses");
      if (document.querySelector(".network-tab c-row").innerText.includes(document.querySelector(".network-tab .address code").textContent)) found.push("the name is said twice");
      const kept = []; navigator.clipboard.writeText = async (t) => { kept.push(t); }; for (const b of document.querySelectorAll(".network-tab .address c-iconbutton button")) b.click(); await wait();
      const shown = [...document.querySelectorAll(".network-tab .address code")].map((c) => c.textContent); if (shown.length !== 3 || kept.join() !== shown.join()) found.push("copied " + kept + " of " + shown); a().click(); await wait(); if (document.querySelector(".network-tab .at")) found.push("addresses do not close");
      return JSON.stringify(found); })()`));
  },
});

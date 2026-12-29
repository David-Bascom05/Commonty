// The devices in the homes the account's boxes stand in, under Settings, Account,
// in a real window (tests/window/look.mjs).
//   node states/home-devices.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const found = [
    { mac: "3c:2a:f4:00:00:01", title: "HP LaserJet Pro MFP M428fdw in the hall upstairs beside the window", maker: "HP", kind: "printer", address: "192.168.7.20", ports: [80, 631] },
    { mac: "00:11:32:00:00:09", title: "attic", maker: "Synology", kind: "nas", address: "192.168.7.30", ports: [445, 5000] },
    { mac: "00:11:32:00:00:0a", title: "", maker: "", kind: "other", address: "192.168.7.31", ports: [] },
  ];
  window.__on = window.__mode === "full" ? [{ ...found[0], address: "hp-laserjet.home.ann.internal" }] : [];
  window.__switched = [];
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "example.com", signIn: [], apps: ["mail"], settings: { cacheMb: 200 }, uploads: { waiting: 0 }, notOnBoxes: [], homesShort: 0,
      account: { username: "ann", ways: [{ key: "1", kind: "device", name: "Laptop", thisDevice: true, vouched: true }], removals: [] } }),
    network: (a) => {
      if (a.do === "homeScan") return { found };
      if (a.do === "homeSwitch") { window.__switched.push([a.device.mac, a.on]); window.__on = window.__on.filter((d) => d.mac !== a.device.mac); if (a.on) window.__on.push({ ...a.device, address: "attic.home.ann.internal", waiting: true }); return { ok: true }; }
      return { boxes: [{ key: "ab", name: "Hall", on: window.__on }], asking: false };
    },
    apps: () => ({ apps: {}, running: {} }), org: () => [],
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "network" && args.action.do === "homeScan" && window.__mode === "refused") return Promise.reject("this box does not reach its home");
    if (name === "network" && args.action.do === "homeScan" && window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

await look({
  app: APP,
  views: [
    ["home", "settings", { tab: "account" }, "document.querySelector('[data-home-box] c-button button').click()", {
      full: [["hp-laserjet.home.ann.internal", true], ["attic", true], ["Nothing to connect to", true], ["Unnamed device", true]],
      empty: [["192.168.7.30", true]], refused: [["does not reach its home", true]], waiting: [["Scanning…", true]] }],
  ],
  also: async (p, mode) => {
    if (mode !== "full") return [];
    const found = [];
    // a device found is off until it is switched on, one without a port has no
    // switch, and one switched off can be switched on again without a scan
    await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "account" }); })`);
    const switches = "[...document.querySelectorAll('[data-home-box] [role=switch]')]";
    await p.until(switches + ".length === 2", "two switches");
    const state = () => p.run(switches + ".map((b) => b.ariaLabel.slice(0, 5) + b.ariaChecked).join()");
    if (await state() !== "HP Latrue,atticfalse") found.push("as found: " + await state());
    await p.run(switches + "[1].click()");
    await p.until("document.querySelector('[data-home-box]').innerText.includes('attic.home.ann.internal')", "the NAS on");
    if (!await p.run("document.querySelector('[data-home-box]').innerText.includes('Waiting for the box')")) found.push("a switch the box has not does not say so");
    await p.run(switches + "[0].click()");
    await p.until(switches + ".filter((b) => b.ariaChecked === 'false').length === 1", "the printer off").catch(() => found.push("a device switched off is gone"));
    const said = await p.run("JSON.stringify(window.__switched)");
    if (said !== JSON.stringify([["00:11:32:00:00:09", true], ["3c:2a:f4:00:00:01", false]])) found.push("switched " + said);
    return found;
  },
});

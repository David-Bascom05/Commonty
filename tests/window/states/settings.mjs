// Settings in a real window (tests/window/look.mjs): what Monty remembers,
// and the devices in the homes the account's boxes stand in.
//   node states/settings.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const LONG = "The spare key to the garden house lies in the blue tin behind the paint on the second shelf, and Ann has the other one; the boiler man comes on the first Monday of March and needs both of them, with the paper from last year";
const NOTES = [{ id: "1", text: "Tea, not coffee", new: true }, { id: "2", text: LONG }, { id: "3", text: "w".repeat(300) }];
const APP = `(() => {
  let notes = ${JSON.stringify(NOTES)};
  window.__edits = [];
  const found = [
    { mac: "3c:2a:f4:00:00:01", title: "HP LaserJet Pro MFP M428fdw in the hall upstairs beside the window", maker: "HP", kind: "printer", address: "192.168.7.20", ports: [80, 631] },
    { mac: "00:11:32:00:00:09", title: "attic", maker: "Synology", kind: "nas", address: "192.168.7.30", ports: [445, 5000] },
    { mac: "00:11:32:00:00:0a", title: "", maker: "", kind: "other", address: "192.168.7.31", ports: [] },
  ];
  window.__on = window.__mode === "full" ? [{ ...found[0], address: "hp-laserjet.home.ann.internal" }] : [];
  window.__switched = [];
  window.NOTE = "[aria-label='What Monty remembers']";
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "commonty.org", signIn: [], apps: ["mail"], settings: {}, account: { username: "ann", ways: [{ kind: "device", name: "Laptop", thisDevice: true }], removals: [] } }),
    network: (a) => {
      if (a.do === "homeScan") return { found };
      if (a.do === "homeSwitch") { window.__switched.push([a.device.mac, a.on]); window.__on = window.__on.filter((d) => d.mac !== a.device.mac); if (a.on) window.__on.push({ ...a.device, address: "attic.home.ann.internal", waiting: true }); return { ok: true }; }
      return { boxes: [{ key: "ab", name: "Hall", on: window.__on }], asking: false };
    },
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    monty: (a) => { if (a.do === "memory_edit") { window.__edits.push(a.text); notes = notes.map((n) => (n.id === a.id ? { ...n, text: a.text } : n)); } return { on: true, notes: window.__mode === "full" ? notes : [] }; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "monty" && window.__mode === "refused") return Promise.reject("the disk does not answer");
    if (name === "monty" && window.__mode === "waiting") return new Promise(() => {});
    if (name === "network" && args.action.do === "homeScan" && window.__mode === "refused") return Promise.reject("this box does not reach its home");
    if (name === "network" && args.action.do === "homeScan" && window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

await look({
  app: APP,
  views: [["monty", "settings", { tab: "monty" }, "", { full: [["Delete", true]], empty: [["Nothing yet", true]] }],
    ["home", "settings", { tab: "account" }, "document.querySelector('[data-home-box] c-button button').click()", {
      full: [["hp-laserjet.home.ann.internal", true], ["attic", true], ["Nothing to connect to", true], ["Unnamed device", true]],
      empty: [["192.168.7.30", true]], refused: [["does not reach its home", true]], waiting: [["Scanning…", true]] }]],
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
    await p.run(`import("./app.js").then((m) => { m.go("settings", { tab: "monty" }); })`);
    await p.until("[...document.querySelectorAll(NOTE)].length === 3", "the notes");
    // each note: all of its words seen, over the width its row leaves it
    const notes = () => p.run(`[...document.querySelectorAll(NOTE)].map((t) => { const r = t.closest(".rows").clientWidth, w = t.getBoundingClientRect().width;
      return { cut: t.scrollHeight > t.clientHeight + 1 || t.scrollWidth > t.clientWidth + 1, narrow: w < (r > 500 ? r - 190 : r - 42), high: t.clientHeight }; })`);
    const hold = async (when) => (await notes()).forEach((n, i) => { if (n.cut) found.push(`note ${i + 1} is cut off ${when}`); if (n.narrow) found.push(`note ${i + 1} is narrower than its row ${when}`); });
    await hold("as it came");
    const before = (await notes())[0].high;
    // it grows as it is written, what is pasted in lines is one line, and Enter saves it
    await p.run(`(() => { const t = document.querySelector(NOTE); t.focus(); t.select(); document.execCommand("insertText", false, ${JSON.stringify(LONG.replace(", ", ",\n"))}); })()`);
    await hold("while it is written");
    if ((await notes())[0].high <= before) found.push("a note does not grow with its words");
    await p.run(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }))`);
    await p.until("window.__edits.length > 0", "the note saved").catch(() => found.push("Enter does not save a note"));
    const saved = await p.run("window.__edits.join('|')");
    if (saved !== LONG) found.push("saved as " + JSON.stringify(saved.slice(0, 60)));
    return found;
  },
});

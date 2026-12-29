// Settings in a real window (tests/window/look.mjs): what Monty remembers,
// what is kept on this device, the button every app keeps things with, and
// the devices in the homes the account's boxes stand in.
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
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "commonty.org", signIn: [], apps: ["mail"], settings: { cacheMb: 200 }, account: { username: "ann", ways: [{ kind: "device", name: "Laptop", thisDevice: true }], removals: [] } }),
    network: (a) => {
      if (a.do === "homeScan") return { found };
      if (a.do === "homeSwitch") { window.__switched.push([a.device.mac, a.on]); window.__on = window.__on.filter((d) => d.mac !== a.device.mac); if (a.on) window.__on.push({ ...a.device, address: "attic.home.ann.internal", waiting: true }); return { ok: true }; }
      return { boxes: [{ key: "ab", name: "Hall", on: window.__on }], asking: false };
    },
    apps: () => ({ apps: {}, running: {} }), org: () => [], storage_usage: () => ({ used: 5e9, limit: 1e11 }),
    here: (a) => { window.__here = [...(window.__here ?? []), a]; const t = (id, bytes, have, more) => ({ app: a.things?.[0].app ?? "files", id, title: id, files: 1, bytes, have, gone: false, ...more });
      if (a.do === "size") return { bytes: 7e9, have: 0, room: window.__room ?? 9e9, fits: (window.__room ?? 9e9) >= 7e9 };
      if (a.do === "keep") window.__kept = a.things.map((x) => t(x.id, 100, window.__have ?? 40));
      if (a.do === "letGo") window.__kept = [];
      return { things: window.__kept ?? (window.__mode === "full" ? [t("Trip", 5e9, 5e9), t("Films and other very long names that go on and on for ever in one line", 9e9, 1e9), t("Old", 0, 0, { gone: true }), t("New", null, null)] : []),
        lately: 0, waits: window.__waits ?? { why: "room", need: 8e9, free: 1e9 }, busy: false }; },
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
    ["storage", "settings", { tab: "storage" }, "", { full: [["Stop keeping", true], ["8.0 GB to come, 1.0 GB free", true], ["1.0 GB of 9.0 GB", true]], empty: [["Kept on this device", false]] }],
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
    // Download, the same in every app: how far it is, stopped, whole, and what
    // does not fit said before anything comes
    const button = async (what, js, until) => { await p.run(js); await p.until(until, what).catch(async () => found.push(`the button: ${what}; it says ${await p.run('window.__b?.textContent + " " + window.__b?.className')}`)); };
    await button("its size", `Promise.all([import("./app.js"), import("./here.js")]).then(([, h]) => { window.__kept = []; window.__waits = { why: "nothing" }; return h.read().then(() => { window.__b = h.button([{ app: "music", id: "a", title: "A" }, { app: "music", id: "b", title: "B" }]); document.querySelector("#view").append(window.__b); }); })`, `window.__b?.textContent === "Download7.0 GB"`);
    await button("how far it is", `window.__here = []; window.__b.querySelector("button").click()`, `window.__b.textContent.startsWith("40%") && window.__b.matches(".coming")`);
    if (await p.run(`window.__here.filter((a) => a.do === "keep").map((a) => a.things.length).join()`) !== "2") found.push("a whole list is not kept in one call");
    await button("stopped", `window.__b.querySelector("button").click()`, `window.__b.textContent.startsWith("Download") && window.__kept.length === 0`);
    await button("whole", `window.__have = 100; window.__b.querySelector("button").click()`, `window.__b.textContent.startsWith("Downloaded")`);
    await button("no longer kept", `window.__b.querySelector("button").click()`, `window.__b.matches(".none")`);
    await button("no room", `window.__room = 1e9; window.__here = []; window.__b.querySelector("button").click()`, `document.querySelector(".c-toast")?.textContent.includes("Not enough room")`);
    if (await p.run(`window.__here.some((a) => a.do === "keep")`)) found.push("what does not fit is begun");
    return found;
  },
});

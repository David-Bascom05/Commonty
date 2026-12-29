// Settings, Monty and Storage in a real window (tests/window/look.mjs): what Monty remembers,
// what is kept on this device, and the button every app keeps things with.
//   node states/monty.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const LONG = "The spare key to the garden house lies in the blue tin behind the paint on the second shelf, and Ann has the other one; the boiler man comes on the first Monday of March and needs both of them, with the paper from last year";
const NOTES = [{ id: "1", text: "Tea, not coffee", new: true }, { id: "2", text: LONG }, { id: "3", text: "w".repeat(300) }];
const APP = `(() => {
  let notes = ${JSON.stringify(NOTES)};
  window.__edits = [];
  window.NOTE = "[aria-label='What Monty remembers']";
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["mail"], settings: { cacheMb: 200 }, account: { username: "ann" } }),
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
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

await look({
  app: APP,
  views: [["monty", "settings", { tab: "monty" }, "", { full: [["Delete", true]], empty: [["Nothing yet", true]] }],
    ["storage", "settings", { tab: "storage" }, "", { full: [["Stop keeping", true], ["8.0 GB to come, 1.0 GB free", true], ["1.0 GB of 9.0 GB", true]], empty: [["Kept on this device", false]] }]],
  also: async (p, mode) => {
    if (mode !== "full") return [];
    const found = [];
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

// Settings, Monty in a real window (tests/window/look.mjs): what Monty remembers.
//   node states/monty.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const LONG = "The spare key to the garden house lies in the blue tin behind the paint on the second shelf, and Ann has the other one; the boiler man comes on the first Monday of March and needs both of them, with the paper from last year";
const NOTES = [{ id: "1", text: "Tea, not coffee", new: true }, { id: "2", text: LONG }, { id: "3", text: "w".repeat(300) }];
const APP = `(() => {
  let notes = ${JSON.stringify(NOTES)};
  window.__edits = [];
  window.NOTE = "[aria-label='What Monty remembers']";
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["mail"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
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
  views: [["monty", "settings", { tab: "monty" }, "", { full: [["Delete", true]], empty: [["Nothing yet", true]] }]],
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
    return found;
  },
});

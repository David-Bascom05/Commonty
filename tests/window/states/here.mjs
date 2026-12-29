// What is kept on this device, in Settings, and the button every app keeps
// things with, in a real window (tests/window/look.mjs).
//   node states/here.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["mail"], settings: { cacheMb: 200 }, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [], storage_usage: () => ({ used: 5e9, limit: 1e11 }),
    here: (a) => { window.__here = [...(window.__here ?? []), a]; const t = (id, bytes, have, more) => ({ app: a.things?.[0].app ?? "files", id, title: id, files: 1, bytes, have, gone: false, ...more });
      if (a.do === "size") return { bytes: 7e9, have: 0, room: window.__room ?? 9e9, fits: (window.__room ?? 9e9) >= 7e9 };
      if (a.do === "keep") window.__kept = a.things.map((x) => t(x.id, 100, window.__have ?? 40));
      if (a.do === "letGo") window.__kept = [];
      return { things: window.__kept ?? (window.__mode === "full" ? [t("Trip", 5e9, 5e9), t("Films and other very long names that go on and on for ever in one line", 9e9, 1e9), t("Old", 0, 0, { gone: true }), t("New", null, null)] : []),
        lately: 0, waits: window.__waits ?? { why: "room", need: 8e9, free: 1e9 }, busy: false }; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

await look({
  app: APP,
  views: [["storage", "settings", { tab: "storage" }, "", { full: [["Stop keeping", true], ["8.0 GB to come, 1.0 GB free", true], ["1.0 GB of 9.0 GB", true]], empty: [["Kept on this device", false]] }]],
  also: async (p, mode) => {
    if (mode !== "full") return [];
    const found = [];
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

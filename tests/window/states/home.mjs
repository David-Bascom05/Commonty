// Home in a real window (tests/window/look.mjs): a game server somebody who is
// no friend invited this person to is said there, and Answer opens it in Games.
//   node states/home.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  window.__offers = [{ id: "craft.sam", name: "craft", owner: "sam" }];
  window.__asked = [];
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["mail", "files", "games"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    games: (a) => { window.__asked.push(a.do);
      if (a.do === "agree") window.__offers = window.__offers.filter((o) => o.id !== a.id);
      return { mine: [], invited: [], offers: window.__mode === "full" ? window.__offers : [], trash: [], listed: true, failed: null }; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "games" && window.__mode === "refused") return Promise.reject("the box does not answer");
    if (name === "games" && window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;
const SAID = "sam invited you to the game server craft. It waits for your answer.";

await look({
  app: APP,
  views: [["home", "home", {}, "", { full: [[SAID, true], ["Answer", true]], empty: [["Answer", false]], refused: [["Answer", false]], waiting: [["Answer", false]] }]],
  also: async (p, mode, width) => {
    if (mode !== "full") return [];
    const found = [];
    const home = () => p.run(`import("./app.js").then((m) => { m.go("home"); })`);
    const rows = `[...document.querySelectorAll(".home-check")].filter((r) => r.getBoundingClientRect().height > 0)`;
    await home();
    await p.until(`${rows}.length === 1`, "the server that waits");
    // the button beside the words, or clear of them below on a phone
    const gap = await p.run(`(() => { const [n, b] = [...${rows}[0].children].map((e) => e.getBoundingClientRect()); return [b.left - n.right, b.top - n.bottom]; })()`);
    if (width > 700 ? gap[0] < 8 : Math.max(...gap) < 8) found.push("the button sticks to the words: " + gap);
    await p.run(`${rows}[0].querySelector("c-button button, c-button").click()`);
    await p.until(`document.querySelector(".games-page .offers:not([hidden])")?.textContent.includes("sam invited you")`, "the invitation in Games").catch(() => found.push("Answer does not open the invitation"));
    const at = await p.run(`document.querySelector(".offers").getBoundingClientRect().bottom <= innerHeight`);
    if (!at) found.push("the invitation is not on the first screen of Games");
    await p.run(`[...document.querySelectorAll(".offers button")].find((b) => b.textContent.includes("Join")).click()`);
    await p.until(`window.__asked.includes("agree")`, "the yes").catch(() => found.push("Join says no yes"));
    await home();
    await p.until(`document.querySelector(".home-page")`, "Home again");
    await p.until(`window.__asked.at(-1) === "servers"`, "Home asked");
    await new Promise((r) => setTimeout(r, 300));
    if (await p.run(`${rows}.length`)) found.push("a server said yes to still waits on Home");
    // two are said in one row
    await p.run(`window.__offers = [{ id: "a.sam", name: "a", owner: "sam" }, { id: "b.mia", name: "b", owner: "mia" }]; import("./app.js").then((m) => { m.go("files"); })`);
    await home();
    await p.until(`${rows}.length === 1 && ${rows}[0].textContent.includes("2 game servers wait for your answer.")`, "two servers").catch(() => found.push("two servers are not said"));
    return found;
  },
});

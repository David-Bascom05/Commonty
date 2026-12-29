// API keys in a real window (tests/window/look.mjs): the list, the one form for
// buckets and repositories, opened from Settings, a bucket and a repository,
// and the secret shown once.
//   node states/keys.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full";
  const every = ["bucket.read", "bucket.list", "bucket.find", "bucket.add", "bucket.overwrite", "bucket.delete"];
  const inBuckets = (names, more) => ({ names, reach: names.length, under: ["*"], asks: false, actions: every, ...more });
  const inRepos = (names, more) => ({ names, reach: names.length, under: ["*"], asks: false, actions: ["repo.fetch", "repo.push", "repo.create-branch"], ...more });
  const key = (id, name, buckets, repos, more) => ({ id, name, made: now - 9e5, ends: now + 26 * 86400, lastUsed: now - 7200, buckets, repos, ...more });
  const keys = [
    key("A", "Backups", inBuckets(["my-backups"], { asks: true }), null),
    key("B", "Build server", inBuckets(["website"], { actions: every.slice(0, 4), under: ["builds/*"] }), inRepos(["blog", "garden"], { actions: ["repo.fetch", "repo.push", "repo.force-push", "repo.release"] })),
    key("C", "A phone app with a rather long name of its own", null, inRepos(["blog"], { actions: ["repo.fetch"] }), { lastUsed: null }),
    key("D", "Old laptop", null, inRepos([], { reach: 1 }), { ends: now - 86400, lastUsed: now - 9e6 }),
  ];
  const view = (made = null) => ({ made, buckets: full() ? ["my-backups", "website"] : [], repos: full() ? ["blog", "garden", "kitchen"] : [], keys: full() ? keys : [] });
  window.__asked = [];
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["files", "git"], settings: {}, account: { username: "ann" }, uploads: { waiting: 0 }, notOnBoxes: [], homesShort: 0 }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    buckets: () => ({ address: "http://127.0.0.1:41731", buckets: full() ? ["my-backups", "website"] : [], public: {}, waiting: [], not_sent: null }),
    git: (a) => ({ repo: { owner: "ann", name: "blog", public: false, defaultBranch: "main", description: "" } })[a.do] ?? {},
    api_keys: (a) => { window.__asked.push(a); return view(a.do === "key" || a.do === "replace" ? { key: { id: "B", secret: "cmty_sk_" + "aB3xY".repeat(9) + "z" }, s3: "http://127.0.0.1:41731", git: "http://127.0.0.1:41732/ann/" } : null); },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "api_keys") {
      if (window.__mode === "refused") return Promise.reject("the disk does not answer");
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
const shut = "document.querySelectorAll('.c-popup-x').forEach((x) => x.click());";
const open = `${shut} [...document.querySelectorAll("#view c-button button")].find((b) => b.textContent === "New key")?.click();`;
const later = (what) => `${open} setTimeout(() => { ${what} }, 60);`;
const on = (name) => `document.querySelector('.key-form c-toggle button[aria-label="${name}"]')?.click();`;
const settings = { tab: "keys" };
const form = [["Name", true], ["Ends", true], ["my-backups", true], ["garden", true], ["Make key", true]];
await look({
  app: APP,
  views: [
    ["list", "settings", settings, shut, { full: [["Build server", true], ["website: Read and add, only names starting with builds/", true], ["blog, garden: Read and write, replace history, releases", true], ["a repository that is gone", true], ["Ended", true]], empty: [["No keys", true]], refused: [["No keys", false], [why, true]], waiting: [["No keys", false]] }],
    ["remove", "settings", settings, "[...document.querySelectorAll('#view c-row .act')].find((b) => b.textContent === 'Remove')?.click()", { full: [["Remove Old laptop?", true], ["will stop working", false]] }],
    ["stop", "settings", settings, "[...document.querySelectorAll('#view c-row .act')].find((b) => b.textContent === 'Stop')?.click()", { full: [["Programs using Backups will stop working.", true]] }],
    ["new", "settings", settings, open, { full: [...form, ["Only names starting with", false], ["Workflows", false]], empty: [["Nothing to reach yet", true]] }],
    ["both", "settings", settings, later(on("my-backups") + on("garden")), { full: [...form, ["Only names starting with", true], ["Workflows", true], ["Replace history", false]] }],
    ["bucket", "buckets", {}, shut, { full: [["Backups", true], ["Build server", true], ["Old laptop", false], ["New key", true]] }],
    ["bucket new", "buckets", {}, open, { full: [...form, ["Only names starting with", true], ["Workflows", false]] }],
    ["repo", "git", { to: "/ann/blog/settings/keys" }, shut, { full: [["Build server", true], ["Backups", false], ["New key", true]] }],
    ["repo new", "git", { to: "/ann/blog/settings/keys" }, open, { full: [...form, ["Only names starting with", false], ["Workflows", true]] }],
    ["old address", "git", { to: "/settings/keys" }, shut, { full: [["Old laptop", true]], empty: [["No keys", true]] }],
    ["secret", "settings", settings, `${shut} setTimeout(() => [...document.querySelectorAll('#view c-row .act')].filter((b) => b.textContent === 'Replace')[1]?.click(), 50)`, { full: [["http://127.0.0.1:41731", true], ["Access key", true], ["http://127.0.0.1:41732/ann/blog.git", true], ["User name", true], ["COMMONTY_ADDRESS=http://127.0.0.1:41732", true]] }],
  ],
  // what is asked for is what was chosen, and nothing of a part left alone
  also: async (p, mode, width) => {
    if (mode !== "full") return [];
    // a question's two answers stand side by side at the row's end, on a phone too
    const answers = JSON.parse(await p.run(`(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      ${shut} (await import("./app.js")).go("settings", { tab: "keys" }); await wait(300);
      [...document.querySelectorAll("#view c-row .act")].find((b) => b.textContent === "Stop").click(); await wait(100);
      const row = document.querySelector("c-row:has(.ask)"), at = [...row.querySelectorAll(".act")].map((b) => b.getBoundingClientRect()), end = row.getBoundingClientRect().right - parseFloat(getComputedStyle(row).paddingRight);
      [...row.querySelectorAll(".act")][0].click(); return JSON.stringify([at[0].top === at[1].top, Math.abs(at[1].right - end) < 2]); })()`));
    if (!answers.every(Boolean)) return [`at ${width} the answers to a question are not side by side at the row's end`];
    const asked = (press) => p.run(`(async () => { const wait = (ms = 80) => new Promise((r) => setTimeout(r, ms));
      ${shut} (await import("./app.js")).go("settings", { tab: "keys" }); await wait(200); ${open} await wait(150); ${press}
      const name = document.querySelector(".key-form input"); name.value = "bot"; name.dispatchEvent(new Event("input", { bubbles: true }));
      window.__asked.length = 0; [...document.querySelectorAll(".c-popup button")].find((b) => b.textContent === "Make key").click(); await wait(150);
      ${shut} const { ends, ...a } = window.__asked.find((x) => x.do === "key") ?? {}; return JSON.stringify({ ...a, days: Math.round((ends - Date.now() / 1000) / 86400) }); })()`);
    const pick = (value) => `document.querySelector(".key-form input[value=${value}]").click();`;
    const found = [], same = (what, got, want) => { const { days, ...rest } = JSON.parse(got); if (days < 30 || days > 31) found.push(`${what}: ends in ${days} days`); if (JSON.stringify(rest) !== JSON.stringify(want)) found.push(`${what}: asked for ${JSON.stringify(rest)}`); };
    const none = { write: false, force: false, delete: false, pulls: false, releases: false, packages: false, workflows: false };
    same("a bucket", await asked(on("website") + pick("change") + on("Ask before replacing or deleting")), { do: "key", name: "bot", buckets: { names: ["website"], may: "change", under: "", asks: true } });
    // asking was for replacing: a key that only adds does not ask
    same("asking put back", await asked(on("website") + pick("change") + on("Ask before replacing or deleting") + pick("add")), { do: "key", name: "bot", buckets: { names: ["website"], may: "add", under: "", asks: false } });
    same("a repository", await asked(on("blog") + on("Write") + on("Replace history") + on("Write")), { do: "key", name: "bot", repos: { names: ["blog"], ...none } });
    same("both", await asked(on("my-backups") + on("garden") + on("Write") + on("Replace history")), { do: "key", name: "bot", buckets: { names: ["my-backups"], may: "read", under: "", asks: false }, repos: { names: ["garden"], ...none, write: true, force: true } });
    // Enter makes it too, once
    const entered = await p.run(`(async () => { const wait = (ms = 100) => new Promise((r) => setTimeout(r, ms));
      ${shut} (await import("./app.js")).go("settings", { tab: "keys" }); await wait(200); ${open} await wait(150); ${on("blog")}
      const name = document.querySelector(".key-form input"); name.value = "bot"; name.dispatchEvent(new Event("input", { bubbles: true })); window.__asked.length = 0;
      for (const _ of [0, 1]) name.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      await wait(200); ${shut} return window.__asked.filter((x) => x.do === "key").length; })()`);
    if (entered !== 1) found.push(`Enter makes ${entered} keys`);
    // a bucket's removal names the keys it stops and the ones it is only taken out of
    const said = await p.run(`(async () => { const wait = (ms = 200) => new Promise((r) => setTimeout(r, ms)), out = []; const { go } = await import("./app.js");
      for (const i of [0, 1]) { go("buckets"); await wait(); [...document.querySelectorAll("#view .act")].filter((b) => b.textContent === "Remove")[i].click(); out.push(document.querySelector("#view .ask").textContent); }
      return JSON.stringify(out); })()`);
    if (said !== JSON.stringify(["These keys stop: Backups. Its files are kept.", "These keys no longer reach it: Build server. Its files are kept."])) found.push(`removing a bucket says ${said}`);
    return found;
  },
});

// The issues of Projects beside a pull request in Git: shown, linked, removed.
//   node states/git.mjs <app/web> <chromium>
// The app's own page with made-up answers; nothing is asked of any network.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { browser, page, serve } from "../corner.mjs";

const APP = `(() => {
  window.__sent = [];
  window.__linked = [{ link: "l1", id: "i1", key: "ENG-7", title: "Beans want a frame that stands up in the wind all summer long", closes: true, write: true, done: false }];
  const thread = { number: 2, kind: "pull", title: "Beans", state: "open", draft: false, author: "ann", created: 1766000000, updated: 1766000000, comments: [], labels: [], base: "main", head: "beans", locked: false,
    body: "", edited: false, assignees: [], milestone: "", reviews: [], queued: null, merged: null, checks: [], stack: [], verified: true, mine: true, canManage: true,
    revisions: [{ n: 1, head: "a".repeat(40), base: "b".repeat(40), time: 1766000000, by: "ann" }], merge: { ready: true, why: [] } };
  const card = { owner: "ann", name: "garden", description: "", topics: [], defaultBranch: "main", public: false, updated: 1766000000, branches: 2, tags: 0, cloneUrl: "", conflicts: [] };
  const git = { repos: () => [card], repo: () => card, refresh: () => card, issue: () => thread, watch: () => ({ level: "all" }), issues: () => ({ open: 0, closed: 0, items: [] }) };
  const projects = {
    linkedFromGit: () => ({ issues: window.__linked }),
    pickIssues: (a) => ({ issues: [{ id: "i2", key: "ENG-8", title: "Water the beans" }, { id: "i3", key: "ENG-9", title: "Paint the shed" }].filter((i) => i.title.toLowerCase().includes((a.text ?? "").toLowerCase())) }),
    linkFromGit: (a) => { window.__linked.push({ link: "l2", id: a.issue, key: "ENG-8", title: "Water the beans", closes: a.closes, write: true, done: true }); return { id: "l2", key: "ENG-8", acting: true }; },
    unlink: (a) => { window.__linked = window.__linked.filter((l) => l.link !== a.id); return {}; },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["git", "projects"], settings: {} });
    if (name === "projects" && ["linkFromGit", "unlink"].includes(args.action.do)) window.__sent.push(args.action);
    const answers = { git, projects }[name];
    return Promise.resolve(structuredClone(answers?.[args.action.do]?.(args.action) ?? null));
  } } };
})();`;

const [web, chromium, shots] = process.argv.slice(2);
const site = await serve(web), b = await browser(chromium);
let failed = 0;
for (const width of [1280, 390]) {
  const p = await page(b, { width, height: 860, script: APP });
  const until = (what, name) => p.until(what, name);
  const press = async (what, name) => { await until(what, name); await p.run(`(() => { const x = ${what}; (x.querySelector("button") ?? x).click(); })()`); };
  const option = (text) => `[...document.querySelectorAll(".c-picker [role=option]")].find((o) => o.textContent.includes("${text}"))`;
  try {
    await p.open(site.url);
    await until("document.querySelector('.home-page .app')", "Home");
    await p.run(`import("./app.js").then((m) => { m.go("git", { to: "/ann/garden/pull/2" }); })`);
    await until("document.querySelector('.linked-row')?.textContent.includes('ENG-7')", "the linked issue");
    if (shots) writeFileSync(`${shots}/git-${width}.png`, await p.shot());
    const fits = await p.run("(() => { const s = document.querySelector('.linked-issues').getBoundingClientRect(); return [...document.querySelectorAll('.linked-issues *')].filter((e) => { const r = e.getBoundingClientRect(); return r.right > s.right + 1 || r.left < s.left - 1; }).map((e) => `${e.localName}.${e.className} ${Math.round(e.getBoundingClientRect().right - s.right)}`); })()");
    assert.deepEqual(fits, [], "stands out of its card");
    await press("document.querySelector('.linked-issues > c-button')", "Link issue");
    await until(`${option("Paint")} && ${option("Water")}`, "the issues");
    await p.run(`(() => { const i = document.querySelector(".c-picker input"); i.value = "water"; i.dispatchEvent(new InputEvent("input", { bubbles: true })); })()`);
    await until(`!${option("Paint")} && ${option("Water")}`, "found by its words");
    await press(option("Water"), "the issue");
    await press(option("Only link"), "whether it closes");
    await until("document.querySelectorAll('.linked-row').length === 2", "both");
    await press("document.querySelector('.linked-row c-iconbutton')", "Remove");
    await until("document.querySelectorAll('.linked-row').length === 1", "one left");
    assert.deepEqual(await p.run("window.__sent"), [{ do: "linkFromGit", repo: "ann/garden", pull: 2, issue: "i2", closes: false }, { do: "unlink", id: "l1" }]);
    console.log(`ok   ${width}`);
  } catch (e) { failed++; console.error(`FAIL ${width}: ${e.message}`); if (shots) writeFileSync(`${shots}/git-${width}-fail.png`, await p.shot()); }
  await p.close();
}
await b.close();
await site.close();
console.log(failed ? `${failed} widths failed` : "Issues are linked beside a pull request");
process.exit(failed ? 1 : 0);

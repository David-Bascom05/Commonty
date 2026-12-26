// A repository's tabs, each pressed for the first time while every answer of
// the app takes 300 ms (docs/design/git.md, Pages): a tab is drawn
// from what was read behind the page before it. The verdict is the page's text
import "./kit/late.js";
import { appData, render, to } from "./screens/git/git.js";

const settle = (ms) => new Promise((done) => setTimeout(done, ms));
const box = document.getElementById("box");
const LATE = 300;
const id = "a".repeat(40);
const who = { name: "ann", time: 1 };
const commit = { id, summary: "Water dry beds", message: "Water dry beds", author: who, committer: who };
const repo = (o, r) => ({ owner: o, name: r, public: o !== "ann", defaultBranch: "main", commits: 1, branches: 1, tags: 0, topics: [], cloneUrl: `commonty://${o}/${r}` });
const talk = { open: 0, closed: 0, items: [] };
const about = { languages: [], contributors: [{ name: "ann", commits: 1 }], days: [], commits: 1, total: 1, counting: false };
const ANSWERS = {
  branches: [{ name: "main", commit }], tags: [], tree: { entries: [{ name: "a.rs", path: "a.rs", kind: "file" }] },
  commits: { commits: [commit] }, commit: { commit, files: [] }, last: {}, readme: null, releases: [], runs: [], packages: [], images: [], caches: [],
  issues: talk, about, contributors: about, watch: { level: "all" },
};
const asked = [];
// each makes a format of its own, slow in every engine: a year of days asked
// for hundreds, and the page stood still meanwhile
let formats = 0;
const said = Date.prototype.toLocaleDateString;
Date.prototype.toLocaleDateString = function (...a) { formats++; return said.apply(this, a); };
let empty = false; // before its first push: nothing that needs a commit answers
const call = async (a) => {
  asked.push(a.do === "public" ? `public ${a.path}` : a.do);
  await settle(LATE);
  if (empty && ["about", "images", "tree", "commits", "readme"].includes(a.do)) throw new Error("no commits yet");
  if (a.do === "repo" || a.do === "refresh") return repo("ann", a.repo);
  if (a.do !== "public") return structuredClone(ANSWERS[a.do] ?? null);
  const [, o, r, what] = a.path.split("/");
  return structuredClone(what ? ANSWERS[what] ?? null : repo(o, r));
};

const out = [];
let failed = 0;
for (const [owner, created] of [["ann"], ["bo"], ["ann", true]]) {
  const whose = created ? "a new repository" : `${owner}'s`;
  let shown = null;
  let at = to.repo(owner, "garden");
  const host = { web: false, readOnly: false, me: () => "ann", go() {}, back() {}, redirect() {}, toast() {}, fail() {} };
  const draw = () => { const next = render(at, host); shown.replaceWith(next); shown = next; };
  host.data = appData(call, () => "ann", draw);
  empty = !!created;
  shown = render(at, host);
  box.replaceChildren(shown);
  await settle(6 * LATE);
  // opened before its first push, and drawn again when that came
  if (created) { empty = false; host.data.moved("garden"); await settle(6 * LATE); }
  const tabs = [...box.querySelectorAll("c-repohead .tabs a")].map((a) => [a.textContent.replace(/[\d\s]+$/, ""), a.getAttribute("href")]);
  if (tabs.length !== (owner === "ann" ? 12 : 10)) { failed++; out.push(`FAIL ${owner}: ${tabs.length} tabs`); }
  // each choice of what is heard can be read whole in its narrow list
  const heard = box.querySelector(".watch-box select");
  const style = getComputedStyle(heard), ink = document.createElement("canvas").getContext("2d");
  ink.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  const room = heard.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
  for (const o of heard.options) if (ink.measureText(o.textContent).width > room) { failed++; out.push(`FAIL ${whose} "${o.textContent}" is cut off`); }
  for (const [name, href] of tabs) {
    at = href;
    asked.length = 0;
    formats = 0;
    const next = render(at, host);
    shown.replaceWith(next);
    shown = next;
    await settle(20);
    const waits = [...box.querySelectorAll("main .empty")].filter((e) => e.textContent === "Loading…");
    const bare = !box.querySelector("main").textContent.trim();
    if (formats > 40) { failed++; out.push(`FAIL ${whose} ${name} makes ${formats} date formats`); }
    if (waits.length || bare) { failed++; out.push(`FAIL ${whose} ${name} waits; it asked ${[...new Set(asked)].join(", ")}`); }
    else out.push(`ok ${whose} ${name}`);
    await settle(3 * LATE);
  }
}
out.push(failed ? `${failed} FAILED` : "TABS OK");
document.getElementById("out").textContent = out.join("\n");

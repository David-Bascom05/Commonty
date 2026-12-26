// A repository's front page over made-up answers (docs/design/git.md, Pages).
// The verdict is the page's text
import "./kit/late.js";
import { render, to } from "./screens/git/git.js";

const settle = (ms = 30) => new Promise((done) => setTimeout(done, ms));
const box = document.getElementById("box");
const id = "a".repeat(40);
const who = { name: "ann", time: 1 };
const commit = { id, summary: "Water dry beds", message: "Water dry beds", author: who, committer: who };

async function page(answers = {}, href = to.repo("ann", "garden")) {
  const asked = [];
  const ANSWERS = {
    repo: { owner: "ann", name: "garden", public: false, defaultBranch: "main", commits: 1, branches: 1 }, branches: [{ name: "main", commit }], tags: [],
    tree: { entries: [{ name: "a.rs", path: "a.rs", kind: "file" }] }, commits: { commits: [commit] }, last: {}, readme: null, releases: [], runs: [],
    commit: { commit, files: [] }, about: null, ...answers,
  };
  const data = new Proxy({}, {
    get: (_, name) => async (...args) => {
      asked.push([name, ...args]);
      const a = name === "aboutNow" && !("aboutNow" in ANSWERS) ? ANSWERS.about : ANSWERS[name];
      return typeof a === "function" ? a(...args) : structuredClone(a ?? null);
    },
  });
  const host = { web: false, readOnly: false, me: () => "ann", data, go: () => {}, back: () => {}, redirect: () => {}, toast: () => {}, fail: () => {} };
  box.replaceChildren(render(href, host));
  await settle(80);
  return { asked: (name) => asked.filter((a) => a[0] === name) };
}

const must = (ok, what) => { if (!ok) throw new Error(what); };
const run = (job, conclusion, started, more = {}) => ({ run: `${job}-${started}`, commit: id, workflow: ".commonty/workflows/test.yml", job, conclusion, started, finished: started + 1, outputs: [], ...more });
const live = (conclusion) => ({ commit: id, workflow: ".commonty/workflows/test.yml", job: "", conclusion, live: true });
const checks = () => box.querySelector("a[aria-label^='Checks']")?.ariaLabel.replace("Checks: ", "");

const TESTS = {
  async "a job that failed and passed when run again says Passed"() {
    await page({ runs: [run("build", "success", 20), run("build", "failure", 10), run("lint", "success", 12)] });
    must(checks() === "Passed", `says ${checks()}`);
  },
  async "a newest attempt that failed says Failed"() {
    await page({ runs: [run("build", "failure", 20), run("build", "success", 10)] });
    must(checks() === "Failed", `says ${checks()}`);
  },
  async "a run going again says Running, and a job not started Waiting"() {
    await page({ runs: [live("running"), run("build", "failure", 10)] });
    must(checks() === "Running", `says ${checks()}`);
    await page({ runs: [run("build", "success", 10), run("release", "waiting", 11)] });
    must(checks() === "Waiting", `says ${checks()}`);
    await page({ runs: [live("failed, 1 still running")] });
    must(checks() === "Failed", `says ${checks()}`);
  },
  async "a commit's runs show the newest attempt, the earlier ones behind it"() {
    await page({ runs: [run("build", "success", 20), run("build", "failure", 10), run("lint", "success", 12)] }, to.commit("ann", "garden", id));
    const card = box.querySelector(".commit-runs");
    const shown = [...card.querySelectorAll(".rrow")].filter((r) => !r.closest("details")).map((r) => r.textContent);
    must(shown.length === 2 && !shown.join(" ").includes("Failed"), `shows ${shown.join(" | ")}`);
    const behind = card.querySelector("details");
    must(behind && !behind.open && behind.querySelector("summary").textContent === "1 earlier attempt", `behind: ${behind?.textContent}`);
    must(behind.querySelector(".rrow").textContent.includes("Failed"), behind.textContent);
  },
  async "a count that stopped short says so"() {
    await page({ about: { languages: [{ name: "rust", bytes: 10 }], contributors: [{ name: "Ann", commits: 200000 }], commits: 200000, cut: true, counting: false } });
    const side = box.querySelector(".about-side").textContent;
    must(side.includes("in the last 200,000 commits"), side);
  },
  async "a count still going is asked for again until done"() {
    let n = 0;
    const answer = (name, counting) => ({ languages: [], contributors: [{ name, commits: 1 }], commits: 1, cut: false, counting });
    const p = await page({ about: answer("Old", true), aboutNow: () => (++n < 2 ? answer("Old", true) : answer("Ann", false)) });
    must(box.querySelector(".about-side").textContent.includes("Old"), "the kept count does not show at once");
    await settle(3500);
    must(box.querySelector(".about-side").textContent.includes("Ann"), "the new count never shows");
    const before = p.asked("aboutNow").length;
    await settle(2500);
    must(p.asked("aboutNow").length === before, "still asking after it is done");
  },
};

const lines = [];
let failed = false;
for (const [name, test] of Object.entries(TESTS)) {
  try { await test(); lines.push(`ok ${name}`); } catch (e) { failed = true; lines.push(`FAILED ${name}: ${e.message}`); }
}
box.replaceChildren();
document.getElementById("out").textContent = `${failed ? "FRONT FAILED" : "FRONT OK"}\n${lines.join("\n")}`;

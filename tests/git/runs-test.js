// The page of a run: its graph, the failed job's log opened where it failed, a
// search that opens the step it finds something in, a log's text never read as
// a page, and stop and run again asking for what they say. The app is made up;
// the verdict is the page's text
import "./kit/late.js";
import { onSite, render, to } from "./screens/git/git.js";

const bad = [], asked = [];
const is = (got, want, what) => { if (got !== want) bad.push(`${what}: ${got}, not ${want}`); };
const commit = "ab".repeat(20), workflow = ".commonty/workflows/test.yml";
const t = Math.floor(Date.now() / 1000) - 600;
const rec = (run, conclusion, started = t, ms = 80) => ({ run, conclusion, started, finished: started + ms, outputs: [{ name: "log", kind: "log", size: 48213 }, { name: "artifacts.tar", kind: "artifact", size: 1200000 }] });
const leg = (name, state, record = null, more = {}) => ({ name, state, record, earlier: [], ...more });
const said = "<img src=z onerror=\"window.pwned=3\"> Plant";
let page = { workflow, name: "Tests", going: true, began: t, by: { event: "push", branch: "main", actor: "ann" }, message: said, state: "failing", jobs: [
  { id: "build", needs: [], state: "legs", legs: [leg("build", "success", rec("r1", "success"))] },
  { id: "lint", needs: [], state: "legs", legs: [leg("lint", "running", null, { sent: t + 500 })] },
  { id: "test", needs: ["build"], state: "legs", legs: [leg("test (linux)", "failure", rec("r2", "failure"), { earlier: [rec("r0", "success", t - 4000)] }), leg("test (mac)", "queued"), leg("test (windows)", "waiting")] },
  { id: "docs", needs: ["build"], state: "skipped", why: null, legs: [] },
  { id: "deploy", needs: ["build", "test", "lint", "docs"], state: "waiting", why: null, legs: [] }] };
const steps = [{ name: "Set up", conclusion: "success", ms: 4200, text: "$ make deps\nneedle one\n", cut: false },
  { name: "Test", conclusion: "failure", ms: 61000, text: `$ make test\n${Array.from({ length: 1200 }, (_, i) => `row ${i}`).join("\n")}\n::error file=src/beds.js,line=12,title=Beds::<img src=y onerror="window.pwned=2"> too few beds%0Aplant more\n::warning file=/tmp/x::dry\n<img src=x onerror="window.pwned=1"> Needle two\nExit code 2\n`, cut: true }];
const answers = {
  repo: async (o, r) => ({ name: r, defaultBranch: "main", public: false }),
  runs: async () => [{ commit, workflow: ".commonty/workflows/docs.yml", job: "docs", conclusion: "success", started: t, finished: t + 5, run: "r9", outputs: [] }, { commit, workflow, live: true, conclusion: "failed", by: { event: "pull_request", branch: "beds", actor: "ann", pull: 7 }, message: said }, { commit, workflow, job: "build", conclusion: "success", started: t, finished: t + 80, run: "r1", outputs: [] }],
  runPage: async () => structuredClone(page),
  runSteps: async (r, run) => { asked.push(["steps", run]); if (run === "r1") return [{ name: "Compile", conclusion: "success", ms: 80000, text: "one\n::warning file=build.rs,line=2::slow\n", cut: false }]; return steps; },
  runStop: async (r, c, w) => { asked.push(["stop", c, w]); page = { ...page, going: false, again: true, state: "failure" }; return { over: 2 }; },
  runAgain: async (r, c, w, all, job) => { asked.push(["again", c, w, all, ...(job ? [job] : [])]); return { queued: 2 }; },
};
const host = {
  web: false, readOnly: false, me: () => "david", go() {}, toast() {}, fail: (e) => bad.push(`failed: ${e}`),
  data: new Proxy(answers, { get: (a, k) => a[k] ?? (async () => []) }),
};
const settle = () => new Promise((r) => { setTimeout(r, 250); });
const work = document.getElementById("work");
const all = (s) => [...work.querySelectorAll(s)];
const press = async (name) => {
  const b = all("button").find((x) => (x.ariaLabel ?? x.textContent) === name);
  if (!b) throw new Error(`no "${name}" button`);
  b.click();
  await settle();
};

try {
  work.append(render(to.actions("david", "garden"), host));
  await settle();
  is(work.querySelector(".run-name")?.getAttribute("href"), to.run("david", "garden", commit, workflow), "the list leads to the run");
  const choose = async (label, value) => {
    const s = all(".run-filter c-select").find((c) => c.querySelector("select").ariaLabel === label || c.textContent.includes(label)).querySelector("select");
    s.value = value;
    s.dispatchEvent(new Event("change", { bubbles: true }));
    await settle();
  };
  const listed = () => all(".rrow .run-name").map((n) => n.textContent).join();
  is(listed(), "test.yml,docs.yml", "all runs");
  is(all(".rrow")[0].querySelector(".said").textContent + all(".rrow .started, .rrow .branch").map((n) => n.textContent).join(), `${said}Pull request #7 by ann,beds`, "what started the one that says it");
  await choose("All states", "passed");
  is(listed(), "docs.yml", "those that passed");
  await choose("All workflows", workflow);
  is(work.querySelector(".rrows .empty")?.textContent, "No run matches", "nothing is both");
  work.replaceChildren(render(to.actions("david", "garden"), host));
  await settle();
  is(all(".run-filter select").map((s) => s.value).join(), `${workflow},passed`, "as it was, on the way back");
  await choose("All states", "");
  is(listed(), "test.yml", "one workflow's");
  await choose("All workflows", "");
  work.replaceChildren(render(to.run("david", "garden", commit, workflow), host));
  await settle();
  is(all(".run-graph .node").length, 5, "the jobs drawn");
  is(all(".run-said, .run-by .started, .run-by .branch").map((n) => n.textContent).join(), `${said},Push by ann,main`, "the commit's message and what started it");
  is(all(".run-graph polyline").length, 5, "the lines drawn");
  is(work.querySelector('.leg[aria-pressed="true"]')?.title, "test (linux)", "opened at the failed job");
  is(all('.log-step[aria-expanded="true"] .name').map((n) => n.textContent).join(), "Test", "and its failed step");
  is(window.pwned, undefined, "a log runs nothing");
  is(all(".log-lines img").length, 0, "a log is text");
  is(all(".log-told li").length, 3, "what the jobs told of, once");
  is(all(".log-told .words")[0].textContent, 'Beds<img src=y onerror="window.pwned=2"> too few beds\nplant moresrc/beds.js:12test (linux)', "an error, as text");
  is(all(".log-told a").map((a) => a.getAttribute("href")).sort().reverse().join(), [to.blob("david", "garden", commit, "build.rs", 2), to.blob("david", "garden", commit, "src/beds.js", 12)].sort().reverse().join(), "only a file of the repository is led to");
  all(".log-step")[1].click();
  await press("Show in log");
  is(work.querySelector("mark.current")?.textContent, 'Error: <img src=y onerror="window.pwned=2"> too few beds', "its place in the log");
  const seen = work.querySelector("mark.current").getBoundingClientRect();
  is(seen.top >= 0 && seen.bottom <= innerHeight, true, "is in sight");
  is(all('.log-step[aria-expanded="true"]').length, 1, "with its step open");
  // another job's leads to that job's log, at its place, and back
  is(all(".log-told .of-job").map((n) => n.textContent).sort().join(), "build,test (linux),test (linux)", "each with its job");
  const showIn = async (name) => { [...all(".log-told li").find((r) => r.textContent.includes(name)).querySelectorAll("button")].at(-1).click(); await settle(); };
  await showIn("slow");
  is(`${work.querySelector('.leg[aria-pressed="true"]')?.title}: ${work.querySelector("mark.current")?.textContent}`, "build: Warning: slow", "another job's place");
  await showIn("too few beds");
  is(`${work.querySelector('.leg[aria-pressed="true"]')?.title}: ${work.querySelector("mark.current")?.textContent.slice(0, 11)}`, "test (linux): Error: <img", "and back");
  const copies = () => all(".log-copy button").map((b) => b.ariaLabel).join();
  is(copies(), "Copy the link to line 1202", "and its address");
  // a press on a line's number
  const numbers = all(".log-lines .n")[0], box = numbers.getBoundingClientRect();
  numbers.dispatchEvent(new MouseEvent("click", { bubbles: true, clientY: box.top + box.height * (2.5 / 400) }));
  is(`${work.querySelector("mark.current")?.textContent} ${copies()}`, "row 1 Copy the link to line 3", "a line marked by its number");
  const input = work.querySelector(".log-find input");
  input.value = "needle";
  input.dispatchEvent(new Event("input", { bubbles: true }));
  await settle();
  is(work.querySelector(".log-find .count").textContent, "1 of 2", "found, whatever its case");
  is(all('.log-step[aria-expanded="true"]').length, 2, "the steps found in are open");
  await press("Next match");
  is(work.querySelector("mark.current")?.textContent, "Needle", "the next one");
  for (const at of ["1 of 2", "2 of 2"]) {
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    is(work.querySelector(".log-find .count").textContent, at, "Enter goes to the next");
  }
  // drawn again while the run goes on: what is open and looked for stays
  page.jobs[1].legs[0].state = "success";
  await new Promise((r) => { setTimeout(r, 3300); });
  is(work.querySelector(".log-find .count").textContent, "2 of 2", "the place kept");
  all(".leg").find((b) => b.title === "deploy").click();
  await settle();
  is(work.querySelector(".run-job .note")?.textContent, "Waiting for build, test, lint, docs", "why it waits");
  await press("Stop");
  is(JSON.stringify(asked.at(-1)), JSON.stringify(["stop", commit, workflow]), "stopped");
  await press("Run failed jobs again");
  is(JSON.stringify(asked.at(-1)), JSON.stringify(["again", commit, workflow, false]), "only what failed");
  await press("Run all again");
  is(JSON.stringify(asked.at(-1)), JSON.stringify(["again", commit, workflow, true]), "all of it");
  await press("Run this job again");
  is(JSON.stringify(asked.at(-1)), JSON.stringify(["again", commit, workflow, false, work.querySelector('.leg[aria-pressed="true"]').title]), "the job shown");
  is(asked.filter((a) => a[0] === "steps").map((a) => a[1]).sort().join(), "r1,r2", "a log is read once");
  // an address with a line opens there, at its attempt; one that is not there opens the job
  const lined = async (line) => { work.replaceChildren(render(to.run("david", "garden", "cd".repeat(20), workflow, "test (linux)", "r0", line), host)); await settle(); return work.querySelector("mark.current")?.textContent; };
  is(`${await lined("2.703")} ${asked.some((a) => a[1] === "r0")}`, "row 701 true", "the line of its address");
  is(all(".run-job .log-told li").length, 2, "an earlier attempt's own, with its log");
  work.replaceChildren(render(to.run("david", "garden", "ef".repeat(20), workflow, "test (linux)", "r0", "9.9"), host));
  await settle();
  is(work.querySelector("mark.current"), null, "no such line");
  answers.blob = async () => ({ id: "b", path: "a.rs", size: 9, text: Array.from({ length: 300 }, (_, i) => `let x = ${i};`).join("\n"), binary: false });
  answers.tree = async () => ({ entries: [] });
  work.replaceChildren(render(to.blob("ann", "garden", "main", "a.rs", 200), host));
  await new Promise((r) => { setTimeout(r, 500); });
  const on = work.querySelector("c-code .line.on"), where = on?.getBoundingClientRect();
  is(on?.querySelector("a.n")?.getAttribute("href"), to.blob("ann", "garden", "main", "a.rs", 200), "a file's line");
  is(where?.top > 0 && where?.bottom < innerHeight, true, "in sight");
  is(onSite(`https://git.commonty.org${to.blob("ann", "garden", "main", "a.rs", 200)}`), to.blob("ann", "garden", "main", "a.rs", 200), "a copied address leads to its page");
  is(onSite("https://git.commonty.org.evil.example/a/b"), null, "another site's does not");
  // Git draws its screen again while the page asks how the run stands: the
  // old page's answer is the new one's too, and it shows
  const usual = answers.runPage, held = [];
  const going = { ...page, going: true, state: "running" }, over = { ...page, going: false, again: true, state: "failure" };
  const draw = () => work.replaceChildren(render(`/david/garden/actions/${commit}/${encodeURIComponent(workflow)}`, host));
  const buttons = () => all(".run-head button").map((b) => b.textContent).join();
  page = going;
  draw();
  await settle();
  is(buttons(), "Stop", "it goes on");
  answers.runPage = () => new Promise((r) => { held.push(r); });
  draw();
  await settle();
  draw();
  await settle();
  for (const r of held) r(structuredClone(over));
  await settle();
  is(buttons(), "Run failed jobs again,Run all again", "a run that is over is shown so on the page drawn last");
  // asked before a newer answer, come after it: the newer one stands
  held.length = 0;
  draw();
  await settle();
  draw();
  await settle();
  held[1](structuredClone(going));
  await settle();
  held[0](structuredClone(over));
  await settle();
  is(buttons(), "Stop", "a late answer changes nothing");
  answers.runPage = usual;
} catch (e) { bad.push(`${e?.stack ?? e}`); }
document.getElementById("out").textContent = bad.length ? `RUNS WRONG\n${bad.join("\n")}` : "RUNS OK";

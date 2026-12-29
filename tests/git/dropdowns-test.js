// Git's dropdowns as a member has them in the app: each is the kit's select,
// starts on the right one and says what was picked. The app is made up; the
// verdict is the page's text
import { render, to } from "./screens/git/git.js";

const bad = [], called = [];
const is = (got, want, what) => { if (got !== want) bad.push(`${what}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`); };
const branch = (name) => ({ name, commit: { id: "a".repeat(40), summary: name, committer: { time: 1 } } });
const said = (name, answer) => async (...a) => { called.push([name, ...a].join(" ")); return answer; };
const answers = {
  keys: async () => ({ keys: [], repos: [], address: "commonty://" }),
  repo: async (o, r) => ({ name: r, defaultBranch: "main", public: true, forkOf: r === "fork" ? "ann/plans" : undefined }),
  branches: async (o) => ["beans", "main", ...(o === "ann" ? ["theirs"] : [])].map(branch),
  tags: async () => [{ name: "v2" }, { name: "v1" }],
  releases: async () => [],
  secrets: async () => [],
  watch: async (o, r, level) => (level ? said("watch")(level) : { level: "participating" }),
  onFailure: async (r, how) => (how ? said("onFailure")(how) : { onFailure: "finish" }),
  issue: async () => ({ kind: "pull", number: 2, title: "Beans", state: "open", author: "david", body: "", created: 1, revisions: [], reviews: [], base: "main", head: "beans", merge: { ready: true }, timeline: [], comments: [], labels: [], checks: [], mine: true, canManage: true }),
  newBranch: async (r, n, from) => { called.push(`newBranch ${n} ${from}`); return branch(n); },
  newRelease: async (r, tag) => { called.push(`newRelease ${tag}`); return { tag, name: tag }; },
  newForkPull: async (r, t, b, base, head) => { called.push(`newForkPull ${base} ${head}`); return { owner: "ann", repo: "plans", number: 1 }; },
  merge: said("merge"),
  unread: async () => ({ records: ["ab".repeat(32)], away: true }),
  setAside: said("setAside", null),
  setPublic: said("setPublic", { public: false }),
};
const host = {
  web: false, readOnly: false, me: () => "david", go() {}, toast() {}, fail: (e) => bad.push(`failed: ${e}`),
  data: new Proxy(answers, { get: (a, k) => a[k] ?? (async () => []) }),
};
const settle = () => new Promise((r) => { setTimeout(r, 60); });
const work = document.getElementById("work");
async function page(href) {
  work.replaceChildren(render(href, host));
  await import("./kit/late.js"); // after the screen is drawn, as app.js does
  await settle();
  for (const s of work.querySelectorAll("select")) if (!s.closest("c-select")) bad.push(`${href}: a select that is not the kit's`);
}
const pick = async (s, value) => { s.select.value = value; s.select.dispatchEvent(new Event("change", { bubbles: true })); await settle(); };
const named = (label) => {
  const s = [...work.querySelectorAll("c-select")].find((x) => x.label === label);
  if (!s) throw new Error(`no "${label}" on the page`);
  is(s.select.labels[0]?.querySelector(".label")?.textContent ?? s.select.ariaLabel, label, `the name of "${label}"`);
  return s;
};
const press = async (label) => { [...work.querySelectorAll("button")].find((b) => b.textContent === label).click(); await settle(); };
const send = async (form) => { form.requestSubmit(); await settle(); };

try {
  await page(to.repo("david", "garden"));
  is(named("Watch").value, "participating", "watching");
  await pick(named("Watch"), "ignore");

  await page(to.settings("david", "garden", "actions"));
  is(named("When a job fails").value, "finish", "a job that fails");
  is(named("When a job fails").disabled, false, "once it is known");
  await pick(named("When a job fails"), "stop");

  // a record no box gives: left out only after the question
  await page(to.settings("david", "garden", "access"));
  [...work.querySelectorAll("button")].find((b) => b.textContent === "Leave out").click();
  await settle();
  const leave = document.querySelector(".c-popup");
  is(called.some((c) => c.startsWith("setAside")), false, "left out before the answer");
  is(/branch rule/.test(leave.textContent) && /away/.test(leave.textContent), true, "what it may be");
  [...leave.querySelectorAll("button")].find((b) => b.textContent === "Leave out").click();
  await settle();

  // asked first, with what others lose
  [...work.querySelectorAll("button")].find((b) => b.textContent === "Make private").click();
  await settle();
  const ask = document.querySelector(".c-popup");
  is(called.some((c) => c.startsWith("setPublic")), false, "made private before the answer");
  is(/what they wrote is hidden/.test(ask.textContent), true, "what others lose");
  [...ask.querySelectorAll("button")].find((b) => b.textContent === "Make private").click();
  await settle();

  await page(to.branches("david", "garden"));
  is(named("From").value, "main", "a new branch's start");
  work.querySelector(".new-branch input").value = "peas";
  named("From").value = "beans";
  await send(work.querySelector(".new-branch"));

  await page(to.releases("david", "garden"));
  await press("New release");
  is(named("Tag").value, "v2", "a release's tag");
  await pick(named("Tag"), "v1");
  await press("Publish");

  await page(to.newPull("david", "fork"));
  is([...named("Into").select.options].map((o) => o.value).join(), "beans,main,theirs", "the original's branches");
  is([named("Into").value, named("From").value].join(), "main,beans", "into and from");
  is(work.querySelector("#pull-title").value, "Beans", "its title");
  await pick(named("Repository"), "here");
  is([...named("Into").select.options].map((o) => o.value).join(), "beans,main", "this repository's branches");
  await pick(named("From"), "main");
  is(work.querySelector("#pull-title").value, "Main", "the title follows");
  await pick(named("Repository"), "original");
  await pick(named("Into"), "theirs");
  await send(work.querySelector(".talk-form"));

  await page(to.pull("david", "garden", 2));
  is(named("How to merge").value, "merge", "how to merge");
  await pick(named("How to merge"), "squash");
  work.querySelector(".tside.merge .gbtn").click();
  await settle();
  is(called.join("; "), `watch ignore; onFailure stop; setAside garden ${"ab".repeat(32)}; setPublic garden false; newBranch peas beans; newRelease v1; newForkPull theirs main; merge garden 2 squash`, "what was asked for");
} catch (e) { bad.push(String(e.stack ?? e)); }

document.getElementById("out").textContent = bad.length ? `DROPDOWNS FAILED\n${bad.join("\n")}` : "DROPDOWNS OK";

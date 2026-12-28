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
};
const host = {
  web: false, readOnly: false, me: () => "david", go() {}, toast() {}, fail: (e) => bad.push(`failed: ${e}`),
  data: new Proxy(answers, { get: (a, k) => a[k] ?? (async () => []) }),
};
const settle = () => new Promise((r) => { setTimeout(r, 60); });
const work = document.getElementById("work");
// until it is so, 4 s at the most: what is still not so is said by the check after it
const seen = async (is) => { for (let i = 0; i < 200 && !is(); i++) await new Promise((r) => { setTimeout(r, 20); }); };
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
const send = async (form) => { form.requestSubmit(); await settle(); };

try {
  await page(to.repo("david", "garden"));
  is(named("Watch").value, "participating", "watching");
  await pick(named("Watch"), "ignore");

  await page(to.settings("david", "garden", "actions"));
  is(named("When a job fails").value, "finish", "a job that fails");
  is(named("When a job fails").disabled, false, "once it is known");
  await pick(named("When a job fails"), "stop");

  // the counts on the tabs, come after the repository, take nothing off the
  // heading, and all of it is written once
  const { data } = host;
  let writings = 0, headed;
  host.data = new Proxy(answers, { get: (_, k) => (k === "issues" ? async () => { await (headed ??= seen(() => work.querySelector("c-repohead .forked"))); return { open: 3, closed: 0, items: [] }; } : data[k]) });
  work.replaceChildren(render(to.tags("david", "fork"), host));
  new MutationObserver((all) => { writings += all.some((m) => m.addedNodes.length) ? 1 : 0; }).observe(work.querySelector("c-repohead"), { childList: true });
  // as long as the page takes to come, then a while for a writing too many
  await seen(() => work.querySelectorAll("c-repohead .tabs .count").length === 2);
  await settle();
  await settle();
  is(work.querySelector("c-repohead .forked")?.textContent, "Forked from ann/plans", "where a fork is from");
  is([...work.querySelectorAll("c-repohead .tabs .count")].map((c) => c.textContent).join(), "3,3", "how many are open");
  is(writings, 2, "the heading's writings: the repository, then both counts");
  host.data = data;

  await page(to.branches("david", "garden"));
  is(named("From").value, "main", "a new branch's start");
  work.querySelector(".new-branch input").value = "peas";
  named("From").value = "beans";
  await send(work.querySelector(".new-branch"));

  await page(to.releases("david", "garden"));
  is(named("Tag").value, "v2", "a release's tag");
  await pick(named("Tag"), "v1");
  await send(work.querySelector(".new-branch"));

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
  is(called.join("; "), "watch ignore; onFailure stop; newBranch peas beans; newRelease v1; newForkPull theirs main; merge garden 2 squash", "what was asked for");
} catch (e) { bad.push(String(e.stack ?? e)); }

document.getElementById("out").textContent = bad.length ? `DROPDOWNS FAILED\n${bad.join("\n")}` : "DROPDOWNS OK";

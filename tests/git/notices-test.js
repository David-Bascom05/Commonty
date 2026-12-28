// The Notifications page over made-up notices: each leads to what it is
// about. The verdict is the page's text
import { render, to } from "./screens/git/git.js";

const bad = [];
const is = (got, want, what) => { if (got !== want) bad.push(`${what}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`); };
const said = { owner: "ann", repo: "garden", title: "Beans", by: "bo", time: 1, text: "", why: "yours", unread: true };
const items = [
  // as notify.rs says a failed run: it has no thread, so no number
  { ...said, number: 0, pull: false, title: ".commonty/workflows/test.yml", what: "ci failed", by: "CI", text: "failed: build", commit: "a".repeat(40) },
  { ...said, number: 3, pull: false, what: "commented" },
  { ...said, number: 4, pull: true, what: "merged" },
  { ...said, number: 0, pull: false, title: "ann/garden", what: "starred" },
];
const host = {
  web: false, readOnly: false, me: () => "ann", go() {}, toast() {}, fail: (e) => bad.push(`failed: ${e}`),
  data: new Proxy({ notifications: async () => ({ unread: 4, items }) }, { get: (a, k) => a[k] ?? (async () => []) }),
};
try {
  const work = document.getElementById("work");
  work.replaceChildren(render(to.notifications(), host));
  await new Promise((r) => { setTimeout(r, 60); });
  const [run, issue, pull, star] = work.querySelectorAll(".nrow");
  is(run.getAttribute("href"), to.actions("ann", "garden"), "a failed run leads to");
  is(run.querySelector(".head").textContent, "CI failed .commonty/workflows/test.yml", "a failed run says");
  is(run.querySelector(".snip").textContent, "failed: build", "its job");
  is(issue.getAttribute("href"), to.issue("ann", "garden", 3), "an issue leads to");
  is(issue.querySelector(".head").textContent, "bo commented Beans #3", "an issue says");
  is(pull.getAttribute("href"), to.pull("ann", "garden", 4), "a pull request leads to");
  is(star.getAttribute("href"), to.repo("ann", "garden"), "a star leads to");
  is(star.querySelector(".head").textContent, "bo starred ann/garden", "a star says");
} catch (e) { bad.push(String(e.stack ?? e)); }

document.getElementById("out").textContent = bad.length ? `NOTICES FAILED\n${bad.join("\n")}` : "NOTICES OK";

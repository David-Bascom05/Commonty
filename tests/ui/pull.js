// A pull request's Files over made-up answers (docs/design/git.md, Pages):
// every file, one alone, and conversations on lines. The verdict is the
// page's text
import "./kit/late.js";
import { render, to } from "./screens/git/git.js";
import { changed } from "./shared/preview/preview.js";

const settle = (ms = 40) => new Promise((done) => setTimeout(done, ms));
const box = document.getElementById("box");
const head = "b".repeat(40), from = "a".repeat(40);
const line = (kind, old, now, text) => ({ kind, old, new: now, text });
const FILES = [
  { path: "beds.txt", status: "modified", additions: 1, deletions: 1, binary: false, truncated: false,
    hunks: [{ header: "@@ -1,2 +1,2 @@", lines: [line("context", 1, 1, "north"), line("del", 2, null, "south"), line("add", null, 2, "south <b>wet</b>")] }] },
  { path: "part.stl", status: "added", additions: 0, deletions: 0, binary: true, truncated: false, hunks: [] },
];
const said = (id, text, at, more = {}) => ({ id, author: "bob", time: 5, text, edited: false, hidden: 0, resolved: false, line: { rev: 1, path: null, line: null, old: null, reply: null, ...at }, reactions: [], ...more });

async function page(href, { comments = [], host: extra = {}, refuse = false, changes = FILES, pull: more = {}, answers = {} } = {}) {
  const asked = [], went = [];
  const pull = { number: 2, kind: "pull", title: "Wet beds", body: "", state: "open", author: "ann", created: 1, labels: [], comments, reviews: [], checks: [], head: "wet", base: "main", mine: true, canManage: true,
    revisions: [{ n: 1, head, base: from, time: 1, by: "ann" }], ...more };
  const ANSWERS = { repo: { owner: "ann", name: "garden", public: false, defaultBranch: "main", commits: 1, branches: 1 }, issues: { open: 0, closed: 0, items: [] }, issue: pull,
    pullDiff: { rev: 1, head, from, files: changes, truncated: false, more: false }, notifications: { unread: 0, items: [] }, ...answers };
  const data = new Proxy({}, { get: (_, name) => async (...args) => {
    asked.push([name, ...args]);
    if (name === "lineComment" && refuse) throw new Error("this conversation is locked");
    return structuredClone(ANSWERS[name] ?? null);
  } });
  const host = { web: false, readOnly: false, me: () => "ann", data, go: (h) => went.push(h), back: () => {}, redirect: () => {}, toast: () => {}, fail: () => {}, ...extra };
  box.replaceChildren(render(href, host));
  await settle(100);
  return { asked: (name) => asked.filter((a) => a[0] === name), went };
}
const must = (ok, what) => { if (!ok) throw new Error(what); };
const all = (s) => [...box.querySelectorAll(s)];
const press = (s, words, top = box) => { const b = [...top.querySelectorAll(s)].find((x) => x.textContent.trim() === words); must(b, `no ${words}`); b.click(); };
const files = to.pullFiles("ann", "garden", 2);

const merged = { state: "merged", merged: { by: "ann", time: 9, commit: "c".repeat(40), rev: 1 } };
const stands = (id = head) => ({ branches: [{ name: "main", commit: { id: from } }, { name: "wet", commit: { id } }] });
const offered = () => all(".tside").some((s) => s.getClientRects().length && s.textContent.includes("Delete branch"));

const TESTS = {
  async "a pull request goes into another branch, picked where its title is edited"() {
    const at = to.pull("ann", "garden", 2);
    const answers = { branches: ["main", "wet", "stable"].map((name) => ({ name, commit: { id: from } })) };
    const p = await page(at, { answers });
    press("button", "Edit", box.querySelector(".thead")); await settle(80);
    const pick = box.querySelector(".retitle-form select");
    must([...pick.options].map((o) => o.value).join() === "main,stable" && pick.value === "main", [...pick.options].map((o) => o.value).join());
    pick.value = "stable"; pick.dispatchEvent(new Event("change", { bubbles: true }));
    press(".retitle-form button", "Save"); await settle(80);
    must(JSON.stringify(p.asked("setIssue")) === JSON.stringify([["setIssue", "ann", "garden", 2, "base", "stable"]]), JSON.stringify(p.asked("setIssue")));
    for (const more of [{ headRepo: "bob/garden" }, { state: "closed" }, { canManage: false }]) {
      await page(at, { answers, pull: more });
      press("button", "Edit", box.querySelector(".thead")); await settle();
      must(!box.querySelector(".retitle-form select"), `offered with ${JSON.stringify(more)}`);
    }
  },
  async "the ways to merge are those the branch's rules take, each saying what it bypasses"() {
    const at = to.pull("ann", "garden", 2), says = () => all(".tside.merge .why").map((w) => w.textContent).join();
    const names = () => all(".tside.merge option").map((o) => o.value).join();
    await page(at, { pull: { merge: { ready: true, why: [] } } });
    must(names() === "merge,squash,rebase" && says() === "", `no rules: ${names()} ${says()}`);
    const p = await page(at, { pull: { merge: { ready: true, why: [], ways: [{ way: "squash", why: [] }, { way: "merge", why: ["Bypassing: linear history"] }] } } });
    must(names() === "squash,merge" && says() === "", `under rules: ${names()} ${says()}`);
    const pick = box.querySelector(".tside.merge select");
    pick.value = "merge"; pick.dispatchEvent(new Event("change", { bubbles: true }));
    must(says() === "Bypassing: linear history", `says ${says()}`);
    pick.value = "squash"; pick.dispatchEvent(new Event("change", { bubbles: true }));
    must(says() === "", `still says ${says()}`);
    press(".tside.merge button", "Merge"); await settle(80);
    must(JSON.stringify(p.asked("merge")) === JSON.stringify([["merge", "garden", 2, "squash"]]), JSON.stringify(p.asked("merge")));
    await page(at, { pull: { merge: { ready: false, why: ["2 approvals needed"] } } });
    must(says() === "2 approvals needed" && box.querySelector(".tside.merge button").disabled, says());
  },
  async "a merged branch is deleted where the merge is read, once asked"() {
    const p = await page(to.pull("ann", "garden", 2), { pull: merged, answers: stands() });
    must(offered(), "not offered");
    press(".tside c-button button", "Delete branch");
    await settle();
    must(!p.asked("deleteBranch").length, "deleted without asking");
    press(".c-popup button", "Delete branch", document);
    await settle(80);
    must(JSON.stringify(p.asked("deleteBranch")) === JSON.stringify([["deleteBranch", "garden", "wet"]]), JSON.stringify(p.asked("deleteBranch")));
    must(!offered() && !document.querySelector(".c-popup"), "still offered");
  },
  async "a branch with anything unmerged, or in use, is not offered"() {
    const at = to.pull("ann", "garden", 2), later = "d".repeat(40);
    const open = (o) => ({ ...stands(), issues: { open: 1, closed: 1, items: [{ number: 3, kind: "pull", title: "x", state: "open", labels: [], ...o }] } });
    const cases = {
      "not merged": { answers: stands() },
      // pushed after the merge: that push is a revision too, and in no other place
      "pushed to since": { pull: { ...merged, revisions: [1, 2].map((n) => ({ n, head: n === 1 ? head : later, base: from, time: n, by: "ann" })) }, answers: stands(later) },
      "of no known revision": { pull: { ...merged, merged: { ...merged.merged, rev: undefined } }, answers: stands() },
      "gone already": { pull: merged, answers: { branches: [{ name: "main", commit: { id: from } }] } },
      "the default branch": { pull: merged, answers: { ...stands(), repo: { owner: "ann", name: "garden", defaultBranch: "wet", commits: 1, branches: 2 } } },
      "another goes into it": { pull: merged, answers: open({ base: "wet", head: "wetter" }) },
      "another comes from it": { pull: merged, answers: open({ base: "dry", head: "wet" }) },
      "a fork's": { pull: { ...merged, headRepo: "bob/garden" }, answers: stands() },
      "another member's": { pull: merged, answers: stands(), host: { me: () => "bob" } },
      "on a phone": { pull: merged, answers: stands(), host: { readOnly: true } },
    };
    for (const [what, how] of Object.entries(cases)) { await page(at, how); must(!offered(), `offered: ${what}`); }
  },
  async "a push between the offer and the answer keeps the branch"() {
    const answers = stands();
    const p = await page(to.pull("ann", "garden", 2), { pull: merged, answers });
    must(offered(), "not offered");
    press(".tside c-button button", "Delete branch");
    await settle();
    answers.branches[1].commit.id = "d".repeat(40);
    press(".c-popup button", "Delete branch", document);
    await settle(80);
    must(!p.asked("deleteBranch").length, "a push was thrown away");
  },
  async "the conversation leads to the files, and back"() {
    const talk = await page(to.pull("ann", "garden", 2));
    press("c-tabs a", "Files");
    must(talk.went[0] === files, `went to ${talk.went}`);
    must(!talk.asked("pullDiff").length, "the change was read before it was asked for");
    const here = await page(files);
    press("c-tabs a", "Conversation");
    must(here.went[0] === to.pull("ann", "garden", 2), `went to ${here.went}`);
  },
  async "every file shows as in a commit, and one alone"() {
    await page(files);
    must(all("c-diff").length === 2, `${all("c-diff").length} files`);
    must(box.textContent.includes("south <b>wet</b>"), "the text is not text");
    must(all(".pull-file-row").map((r) => r.querySelector(".name").textContent).join() === "All 2 files,beds.txt,part.stl", "the list");
    await page(to.pullFiles("ann", "garden", 2, "part.stl"));
    must(all("c-diff").length === 1 && all("c-diff .path")[0].textContent === "part.stl", "not that file alone");
    must(all(".pull-file-row[aria-current]").length === 1, "the list does not say which");
  },
  async "a comment is written on a line of either side"() {
    const p = await page(files);
    const numbers = all("c-diff button.n");
    must(numbers.map((b) => b.textContent).join() === "1,2,2", `numbers ${numbers.map((b) => b.textContent)}`);
    numbers[1].click();
    await settle();
    box.querySelector(".line-form c-field").value = "Why gone?";
    press(".line-form c-button button", "Comment");
    await settle(80);
    must(JSON.stringify(p.asked("lineComment")[0]) === JSON.stringify(["lineComment", "ann", "garden", 2, { path: "beds.txt", line: 2, old: true, text: "Why gone?" }]), JSON.stringify(p.asked("lineComment")));
    must(p.asked("issue").length === 2, "the pull request was not read again");
  },
  async "a refused comment keeps its words and says why"() {
    await page(files, { refuse: true });
    all("c-diff button.n")[0].click();
    await settle();
    box.querySelector(".line-form c-field").value = "Kept";
    press(".line-form c-button button", "Comment");
    await settle(80);
    must(box.querySelector(".line-form textarea")?.value === "Kept", "the words are gone");
    must(box.querySelector(".line-form").textContent.includes("locked"), "it does not say why");
  },
  async "a conversation stands under its line, is answered and resolved"() {
    const comments = [said("c1", "How wet?", { path: "beds.txt", line: 2, old: false }), said("c2", "Very.", { reply: "c1" }), said("c3", "Done", { path: "beds.txt", line: 1, old: false }, { resolved: true })];
    const p = await page(files, { comments });
    const under = all("c-diff .under");
    must(under.length === 2 && under[1].previousElementSibling.classList.contains("add"), "not under its line");
    must(under[1].textContent.includes("How wet?") && under[1].textContent.includes("Very."), under[1].textContent);
    must(under[0].querySelector("details") && !under[0].querySelector("details").open, "a resolved one is open");
    press("c-button button", "Reply", under[1]);
    await settle();
    under[1].querySelector(".line-form c-field").value = "Ok";
    press(".line-form c-button button", "Reply");
    await settle(80);
    must(JSON.stringify(p.asked("lineComment")[0][4]) === JSON.stringify({ reply: "c1", text: "Ok" }), JSON.stringify(p.asked("lineComment")));
    press("c-button button", "Resolve", all("c-diff .under")[1]);
    await settle(80);
    must(p.asked("setIssue")[0].slice(4).join() === "resolve,on,c1", JSON.stringify(p.asked("setIssue")));
  },
  async "one of an earlier revision, or of a line not shown, says which"() {
    await page(files, { comments: [said("c1", "Old", { path: "beds.txt", line: 2, old: false, rev: 0 }), said("c2", "Far", { path: "beds.txt", line: 90, old: false }), said("c3", "Lost", { path: "gone.txt", line: 1, old: false, rev: 0 })] });
    must(!all("c-diff .under").length, "it stands under a line it was not on");
    const notes = all(".line-apart .note").map((n) => n.textContent).join("|");
    must(notes === "Line 2 of revision 0|Line 90|gone.txt, line 1 of revision 0", notes);
  },
  async "a file with a viewer of its own opens in it, with both sides"() {
    const seen = [];
    const p = await page(files, { host: { changed: (f) => { seen.push(f); return f.text ? null : document.createElement("hr"); } } });
    must(all("hr").length === 1 && all("c-diff").length === 1, "the viewer is not used");
    const stl = seen.find((f) => f.name === "part.stl");
    must(stl.old === null && stl.id.includes(head) && stl.id.includes(from), "what is before an added file");
    await seen[0].old(); await seen[0].now();
    must(p.asked("bytes").map((a) => a.slice(1).join()).join("|") === `garden,${from},beds.txt,|garden,${head},beds.txt,`, JSON.stringify(p.asked("bytes")));
  },
  async "what the app draws of a file, and the files beside it, are asked of their side"() {
    const seen = [];
    const p = await page(files, { host: { changed: (f) => { seen.push(f); return null; } } });
    await seen[0].shapes.old(); await seen[0].shapes.now();
    await seen[0].beside("beds/paint.mtl", "old"); await seen[0].beside("beds/paint.mtl", "now");
    must(p.asked("bytes").map((a) => a.slice(1).join()).join("|") === [`garden,${from},beds.txt,true`, `garden,${head},beds.txt,true`, `garden,${from},beds/paint.mtl,`, `garden,${head},beds/paint.mtl,`].join("|"), JSON.stringify(p.asked("bytes")));
  },
  async "every type with a viewer opens in it here too"() {
    const names = ["stl", "3mf", "obj", "step", "stp", "iges", "x_t", "fg", "dwg", "dxf", "gbr", "drl", "kicad_pcb", "kicad_mod", "kicad_sch", "kicad_sym", "svg", "csv", "urdf", "png"].map((end) => `a.${end}`);
    await page(files, { host: { changed }, changes: [...names, "a.txt"].map((path) => ({ ...FILES[1], path, status: "modified" })) });
    const without = all(".pull-file").map((f, i) => (f.firstElementChild.localName === "c-preview" ? "" : names[i] ?? "a.txt")).filter(Boolean);
    must(all(".pull-file").length === names.length + 1 && without.join() === "a.txt", `without: ${without}`);
  },
  async "a file chosen in the list is brought to the top, and one drawn again stays"() {
    const many = Array.from({ length: 60 }, (_, i) => ({ ...FILES[0], path: `beds${i}.txt` }));
    const lines = Array.from({ length: 200 }, (_, i) => line("add", null, i + 1, "a bed"));
    const changes = [{ ...FILES[0], path: "long.txt", hunks: [{ header: "@@ -0,0 +1,200 @@", lines }] }, ...many];
    box.style.cssText = "height: 400px; overflow: auto";
    try {
      const p = await page(files, { changes });
      box.addEventListener("go", (e) => p.went.push(e.detail), { once: true });
      box.querySelectorAll(".pull-file-row")[1].click();
      const at = to.pullFiles("ann", "garden", 2, "long.txt");
      must(p.went[0] === at, `to ${p.went}`);
      const top = () => Math.round(all(".pull-file")[0].getBoundingClientRect().top - box.getBoundingClientRect().top);
      await page(at, { changes });
      // it is brought there in the next frame drawn, which can come late
      for (let n = 0; n < 50 && top() !== 12; n++) await settle(20);
      must(top() === 12, `${top()} from the top`);
      box.scrollTop = 0;
      await page(at, { changes });
      must(box.scrollTop === 0, "drawn again it moved");
    } finally { box.style.cssText = ""; }
  },
  async "another member's files are not read for a viewer"() {
    let called = 0;
    await page(files, { host: { me: () => "bob", changed: () => { called += 1; return null; } } });
    must(!called && all("c-diff").length === 2, `${called} opened`);
  },
};

const lines = [];
let failed = false;
for (const [name, test] of Object.entries(TESTS)) {
  try { await test(); lines.push(`ok ${name}`); } catch (e) { failed = true; lines.push(`FAILED ${name}: ${e.message}`); }
}
box.replaceChildren();
document.getElementById("out").textContent = `${failed ? "PULL FAILED" : "PULL OK"}\n${lines.join("\n")}`;

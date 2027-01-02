// The page for branch and tag rules: a set with every rule, opened and saved
// again unchanged, is the set that was read; a new one, and a delete, ask for
// what they say. The app is made up; the verdict is the page's text
import "./kit/late.js";
import { render, to } from "./screens/git/git.js";

const bad = [], asked = [];
const is = (got, want, what) => { if (got !== want) bad.push(`${what}: ${got}, not ${want}`); };
const all = { name: "main", tags: false, enforcement: "evaluate", include: ["~DEFAULT_BRANCH", "release/*"], exclude: ["release/old"],
  rules: [
    { type: "creation" }, { type: "update" }, { type: "deletion" }, { type: "nonFastForward" }, { type: "linearHistory" }, { type: "signatures" },
    { type: "pullRequest", approvals: 2, dismissStale: true, codeOwners: false, lastPush: true, resolved: false, methods: ["merge", "rebase"] },
    { type: "checks", names: ["test (linux, x86)"], strict: true, elsewhere: false },
    { type: "deployments", envs: ["release"] }, { type: "mergeQueue", depth: 3 }, { type: "workflows", paths: [".commonty/workflows/test.yml"] },
    { type: "message", op: "startsWith", negate: false, text: "git: " }, { type: "authorEmail", op: "endsWith", negate: true, text: "@x" },
    { type: "committerEmail", op: "contains", negate: false, text: "@" }, { type: "refName", op: "glob", negate: false, text: "v*" },
    { type: "filePath", paths: ["secret/**"] }, { type: "pathLength", most: 200 }, { type: "extension", exts: ["exe"] }, { type: "fileSize", most: 1234567 },
    { type: "folder", path: "core", approvals: 1, codeOwners: true, writers: ["ab".repeat(32)] },
  ],
  bypass: [{ role: "manage", pullsOnly: true }, { role: "comment", pullsOnly: false }, { account: "cd".repeat(32), rule: 3, pullsOnly: false }] };
let sets = [all];
const answers = {
  repo: async (o, r) => ({ name: r, defaultBranch: "main", public: true }),
  rulesets: async () => ({ sets }),
  rulesetSave: async (r, set) => { asked.push(["save", set]); sets = [...sets.filter((s) => s.name !== set.name), set]; return { sets }; },
  rulesetDelete: async (r, name) => { asked.push(["delete", name]); sets = sets.filter((s) => s.name !== name); return { sets }; },
};
const host = {
  web: false, readOnly: false, me: () => "david", go() {}, toast() {}, fail: (e) => bad.push(`failed: ${e}`),
  data: new Proxy(answers, { get: (a, k) => a[k] ?? (async () => []) }),
};
const settle = () => new Promise((r) => { setTimeout(r, 60); });
const work = document.getElementById("work");
const field = (label) => [...work.querySelectorAll("c-field")].find((f) => f.label === label);
const edit = (name) => press("Edit", [...work.querySelectorAll(".rule-page .setting")].find((r) => r.querySelector("h3")?.textContent === name));
const press = async (name, at = work) => {
  const b = [...at.querySelectorAll("button")].find((x) => (x.ariaLabel ?? x.textContent) === name);
  if (!b) throw new Error(`no "${name}" button`);
  b.click();
  await settle();
};

try {
  work.append(render(to.settings("david", "garden", "rules"), host));
  await settle();
  await edit("main");
  is(work.querySelectorAll(".rule-list .rule h3").length, 20, "the rules shown");
  await press("Save");
  is(JSON.stringify(asked[0]), JSON.stringify(["save", all]), "saved unchanged");
  is(work.querySelector(".saved").textContent, "Saved", "said where it was saved");

  await press("New rule");
  await press("Make the rule");
  is(asked.length, 1, "nothing saved without a name");
  field("Name").value = "main";
  await press("Make the rule");
  is(asked.length, 1, "a name in use is refused");
  field("Name").value = "names";
  const add = [...work.querySelectorAll("c-select")].find((s) => s.label === "Add a rule");
  add.value = "deletion";
  add.select.dispatchEvent(new Event("change", { bubbles: true }));
  await press("Make the rule");
  is(JSON.stringify(asked[1]?.[1]), JSON.stringify({ name: "names", tags: false, enforcement: "active", include: ["~DEFAULT_BRANCH"], exclude: [], rules: [{ type: "deletion" }], bypass: [] }), "a new set");

  await edit("names");
  await press("Delete");
  await press("Delete", document.querySelector(".c-popup"));
  is(JSON.stringify(asked[2]), JSON.stringify(["delete", "names"]), "deleted");
} catch (e) { bad.push(String(e.stack ?? e)); }

document.getElementById("out").textContent = bad.length ? `RULES FAILED\n${bad.join("\n")}` : "RULES OK";

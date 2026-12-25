// Git, a repository's branch and tag rules (docs/design/git.md, Branch
// protection): the sets by name, one open at a time to change. A set is one
// record, so it is saved whole, with every rule it held
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import "../../kit/select.js";
import "../../kit/toggle.js";

const lines = (v) => v.split("\n").map((s) => s.trim()).filter(Boolean);

// a switch with its words
function opt(text, on) {
  const t = el("c-toggle", { label: text });
  t.checked = on;
  return { node: el("label", { className: "rule-opt" }, t, el("span", { text })), get: () => t.checked };
}
function pick(text, options, value, changed) {
  const s = el("c-select", { label: text, bare: true, size: "small", value, options: options.map(([v, l]) => ({ value: v, label: l })) });
  if (changed) s.addEventListener("change", () => changed(s.value));
  return { node: s, get: () => s.value };
}
function input(text, value, props = {}) {
  const i = el("input", { ariaLabel: text, value: String(value ?? ""), autocomplete: "off", spellcheck: false, ...props });
  return { node: el("label", { className: "rule-field" }, el("span", { text }), i), get: () => i.value.trim(), exact: () => i.value };
}
const number = (text, value, most) => {
  const f = input(text, value, { type: "number", min: 0, max: most });
  return { node: f.node, get: () => Number(f.get()) };
};
// one a line: a check's name may hold a comma
function list(text, value) {
  const t = el("textarea", { ariaLabel: text, value: (value ?? []).join("\n"), rows: 3, spellcheck: false });
  return { node: el("label", { className: "rule-field" }, el("span", { text: `${text}, one a line` }), t), get: () => lines(t.value) };
}

const OPS = [["startsWith", "starts with"], ["endsWith", "ends with"], ["contains", "contains"], ["glob", "matches"]];
const pattern = (r) => {
  const op = pick("Must", OPS, r.op ?? "startsWith");
  const negate = opt("Refuse what does", r.negate ?? false);
  // a space at either end is part of a pattern
  const typed = input("Text", r.text ?? "");
  return { op, negate, text: { node: typed.node, get: typed.exact } };
};
const METHODS = [["merge", "Merge commit"], ["squash", "Squash"], ["rebase", "Rebase"]];

// each rule: its words, and the fields that say it
const RULES = {
  creation: ["Only those who bypass may create", () => ({})],
  update: ["Only those who bypass may update", () => ({})],
  deletion: ["Refuse deleting", () => ({})],
  nonFastForward: ["Refuse force pushes", () => ({})],
  linearHistory: ["Require a linear history", () => ({})],
  signatures: ["Require signed commits", () => ({})],
  pullRequest: ["Require a pull request", (r) => {
    const methods = METHODS.map(([v, l]) => [v, opt(l, (r.methods ?? []).includes(v))]);
    return {
      approvals: number("Approvals needed", r.approvals ?? 1, 10),
      dismissStale: opt("A new push drops earlier approvals", r.dismissStale),
      codeOwners: opt("Code owners must approve", r.codeOwners),
      lastPush: opt("Someone else must approve the last push", r.lastPush),
      resolved: opt("Conversations must be resolved", r.resolved),
      // none named allows all
      methods: { node: el("div", { className: "rule-group" }, el("span", { text: "Merge ways allowed (none chosen: all)" }), methods.map(([, f]) => f.node)), get: () => methods.filter(([, f]) => f.get()).map(([v]) => v) },
    };
  }],
  checks: ["Require checks to pass", (r) => ({
    names: list("Checks", r.names),
    strict: opt("The branch must be up to date", r.strict),
    elsewhere: opt("Checks run elsewhere count", r.elsewhere),
  })],
  deployments: ["Require deployments", (r) => ({ envs: list("Environments", r.envs) })],
  mergeQueue: ["Require the merge queue", (r) => ({ depth: number("Tested together", r.depth ?? 1, 100) })],
  workflows: ["Require workflows", (r) => ({ paths: list("Workflow files", r.paths) })],
  message: ["Commit messages", pattern],
  authorEmail: ["Author addresses", pattern],
  committerEmail: ["Committer addresses", pattern],
  refName: ["Branch or tag names", pattern],
  filePath: ["Refuse file paths", (r) => ({ paths: list("Paths", r.paths) })],
  pathLength: ["Limit path length", (r) => ({ most: number("Characters", r.most ?? 255, 65535) })],
  extension: ["Refuse file types", (r) => ({ exts: list("Extensions", r.exts) })],
  fileSize: ["Limit file size", (r) => {
    const mb = input("Megabytes", (r.most ?? 100e6) / 1e6, { type: "number", min: 0, step: "any" });
    return { most: { node: mb.node, get: () => Math.round(Number(mb.get()) * 1e6) } };
  }],
  folder: ["Guard a folder", (r) => ({
    path: input("Folder", r.path ?? ""),
    approvals: number("Approvals needed", r.approvals ?? 0, 10),
    codeOwners: opt("Code owners must approve", r.codeOwners),
    writers: list("Accounts that may write, by key", r.writers),
  })],
};

function ruleBlock(r, gone) {
  const [words, build] = RULES[r.type];
  const fields = build(r);
  const node = el("div", { className: "rule" },
    el("div", { className: "rule-head" }, el("h3", { text: words }),
      el("button", { type: "button", className: "gbtn", text: "Remove", ariaLabel: `Remove: ${words}`, onclick: () => gone(node) })),
    Object.values(fields).map((f) => f.node));
  return { node, get: () => Object.fromEntries([["type", r.type], ...Object.entries(fields).map(([k, f]) => [k, f.get()])]) };
}

const WHO = [["owner", "The owner"], ["manage", "Manage and up"], ["write", "Write and up"], ["account", "One account"]];
function bypassBlock(b, gone) {
  const account = input("Account key", b.account ?? "");
  const shows = (v) => { account.node.hidden = v !== "account"; };
  const who = pick("Who", WHO.some(([v]) => v === b.role) || !b.role ? WHO : [...WHO, [b.role, b.role]], b.account ? "account" : b.role, shows);
  shows(who.get());
  const pulls = opt("Only by a pull request", b.pullsOnly);
  const node = el("div", { className: "rule bypass" }, who.node, account.node, pulls.node,
    el("button", { type: "button", className: "gbtn", text: "Remove", ariaLabel: "Remove who may bypass", onclick: () => gone(node) }));
  // a bypass of one rule keeps naming that rule
  return { node, get: () => ({ ...(who.get() === "account" ? { account: account.get() } : { role: who.get() }), ...(b.rule === undefined ? {} : { rule: b.rule }), pullsOnly: pulls.get() }) };
}

const NEW = { name: "", tags: false, enforcement: "active", include: ["~DEFAULT_BRANCH"], exclude: [], rules: [], bypass: [] };
const WAYS = [["active", "Enforced"], ["evaluate", "Reported only"], ["disabled", "Off"]];

// one set to change: saved whole, `done` told when to go back to the list
function editor(host, repo, set, taken, done) {
  const fresh = !set;
  set ??= NEW;
  const name = input("Name", set.name, { maxLength: 100, readOnly: !fresh });
  const kind = pick("For", [["branches", "Branches"], ["tags", "Tags"]], set.tags ? "tags" : "branches");
  const way = pick("Enforcement", WAYS, set.enforcement);
  const include = list("Names covered (~DEFAULT_BRANCH, ~ALL or a pattern)", set.include);
  const exclude = list("Left out", set.exclude);

  // the blocks in the order shown, which is the order saved
  const group = (make, items) => {
    const box = el("div", { className: "rule-list" });
    const all = [];
    const gone = (node) => { all.splice(all.findIndex((x) => x.node === node), 1); node.remove(); };
    const add = (item) => { const b = make(item, gone); all.push(b); box.append(b.node); };
    items.forEach(add);
    return { box, add, get: () => all.map((b) => b.get()) };
  };
  const rules = group(ruleBlock, set.rules);
  const bypass = group(bypassBlock, set.bypass ?? []);
  const adding = el("c-select", { label: "Add a rule", bare: true, size: "small", value: "",
    options: [{ value: "", label: "Add a rule…" }, ...Object.entries(RULES).map(([value, [label]]) => ({ value, label }))] });
  adding.addEventListener("change", () => {
    if (adding.value) rules.add({ type: adding.value });
    adding.value = "";
  });

  const said = el("span", { className: "said", role: "alert" });
  const go = el("button", { type: "submit", className: "gbtn primary big", text: fresh ? "Make the rule" : "Save" });
  const gone = fresh ? null : el("button", { type: "button", className: "gbtn big danger", text: "Delete", onclick: () => confirmPopup({ title: `Delete ${set.name}?`, text: "What it refused is allowed again.", yes: "Delete",
    onyes: () => host.data.rulesetDelete(repo, set.name).then(() => done(`${set.name} is deleted`)).catch((e) => { said.textContent = String(e); }) }) });

  return el("form", { className: "card rule-edit", onsubmit: (e) => {
    e.preventDefault();
    const next = { name: name.get(), tags: kind.get() === "tags", enforcement: way.get(), include: include.get(), exclude: exclude.get(), rules: rules.get(), bypass: bypass.get() };
    if (!next.name) { said.textContent = "Give it a name"; return; }
    if (fresh && taken.includes(next.name)) { said.textContent = `There is already a rule called ${next.name}`; return; }
    go.disabled = true;
    said.textContent = "";
    host.data.rulesetSave(repo, next).then(() => done("Saved")).catch((err) => { said.textContent = String(err); go.disabled = false; });
  } },
    name.node,
    el("div", { className: "rule-pair" }, el("span", {}, kind.node), el("span", {}, way.node)),
    include.node, exclude.node,
    el("h2", { text: "Rules" }), rules.box, adding,
    el("h2", { text: "Who may bypass" }), bypass.box,
    el("button", { type: "button", className: "gbtn rule-add", text: "Add who may bypass", onclick: () => bypass.add({ role: "owner", pullsOnly: false }) }),
    said,
    el("div", { className: "buttons" }, go, el("button", { type: "button", className: "gbtn big", text: "Cancel", onclick: () => done("") }), el("span", { className: "grow" }), gone));
}

// the sets of a repository: the list, or one of them open
export function rulesPage(host, repo) {
  const body = el("div", { className: "rule-page" });
  const show = (sets, note) => {
    const open = (set) => body.replaceChildren(editor(host, repo, set, sets.map((s) => s.name), (said) => load(said)));
    body.replaceChildren(
      el("div", { className: "rule-bar" }, el("span", { className: "saved", role: "status", text: note }),
        el("button", { type: "button", className: "gbtn primary", text: "New rule", onclick: () => open(null) })),
      el("div", { className: "card" }, sets.length ? sets.map((s) => el("div", { className: "setting" },
        el("h3", { text: s.name }),
        el("span", { className: "note", text: `${s.tags ? "Tags" : "Branches"}: ${s.include.join(", ")}` }),
        el("c-badge", { text: WAYS.find(([v]) => v === s.enforcement)?.[1] ?? s.enforcement, tone: s.enforcement === "active" ? "green" : "grey" }),
        el("button", { type: "button", className: "gbtn", text: "Edit", ariaLabel: `Edit ${s.name}`, onclick: () => open(s) })))
        : el("div", { className: "setting" }, el("span", { className: "note", text: "No rules: every push you allow goes in." }))));
  };
  const load = (note = "") => host.data.rulesets(repo).then((r) => show(r.sets, note))
    .catch((e) => body.replaceChildren(el("p", { className: "said", role: "alert", text: String(e) })));
  load();
  return body;
}

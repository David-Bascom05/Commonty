// Git, a repository's branch and tag rules (docs/design/git.md, Branch
// protection): the sets by name, one open at a time to change. A set is one
// record, so it is saved whole, with every rule it held
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import "../../kit/button.js";
import "../../kit/field.js";
import { says } from "../../kit/failure.js";

const lines = (v) => v.split("\n").map((s) => s.trim()).filter(Boolean);

// a box with its words
function opt(text, on) {
  const t = el("c-check", { label: text, checked: Boolean(on) });
  return { node: t, get: () => t.checked };
}
function pick(text, options, value, changed) {
  const s = el("c-select", { label: text, bare: true, size: "small", value, options: options.map(([v, l]) => ({ value: v, label: l })) });
  if (changed) s.addEventListener("change", () => changed(s.value));
  return { node: s, get: () => s.value };
}
function input(text, value, props = {}) {
  const i = el("c-field", { label: text, value: String(value ?? ""), ...props });
  return { node: i, get: () => i.value.trim(), exact: () => i.value };
}
// left empty it is no number: saved as 0 it would ask no approval, or refuse every file
const number = (text, value, most) => {
  const f = input(text, value, { type: "number", min: "0", max: String(most) });
  return { node: f.node, get: () => filled(text, f.get()) };
};
function filled(text, typed) {
  if (typed === "") throw new Error(`Fill in ${text}`);
  return Number(typed);
}
// one a line: a check's name may hold a comma
function list(text, value) {
  const t = input(`${text}, one a line`, (value ?? []).join("\n"), { lines: 3 });
  return { node: t.node, get: () => lines(t.exact()) };
}

// one choice for must or must not and how; a pattern this version does not know stays
const OPS = [["startsWith", "start with"], ["endsWith", "end with"], ["contains", "contain"], ["glob", "match"]];
const CHOICES = OPS.flatMap(([v, l]) => [[v, `Must ${l}`], [`not ${v}`, `Must not ${l}`]]);
const pattern = (r) => {
  const now = `${r.negate ? "not " : ""}${r.op ?? "startsWith"}`;
  const how = pick("Each one", CHOICES.some(([v]) => v === now) ? CHOICES : [...CHOICES, [now, now]], now);
  // a space at either end is part of a pattern
  const typed = input("Text", r.text ?? "");
  return { op: { node: how.node, get: () => how.get().replace("not ", "") }, negate: { node: null, get: () => how.get().startsWith("not ") }, text: { node: typed.node, get: typed.exact } };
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
    const mb = input("Megabytes", (r.most ?? 100e6) / 1e6, { type: "number", min: "0", step: "any" });
    return { most: { node: mb.node, get: () => Math.round(filled("Megabytes", mb.get()) * 1e6) } };
  }],
  folder: ["Guard a folder", (r) => ({
    path: input("Folder", r.path ?? ""),
    approvals: number("Approvals needed", r.approvals ?? 0, 10),
    codeOwners: opt("Code owners must approve", r.codeOwners),
    // chosen by name once a name can be looked up; those there are stay
    writers: { node: r.writers?.length ? el("span", { className: "note", text: `${r.writers.length} named accounts may write here` }) : null, get: () => r.writers ?? [] },
  })],
};

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const tried = (get) => { try { return get(); } catch { return undefined; } };

// what was read with what the fields changed: a field left alone, and one the
// form does not show, stay exactly as they were
function changed(read, fields) {
  const first = Object.fromEntries(Object.entries(fields).map(([k, f]) => [k, tried(f.get)]));
  return () => {
    const next = { ...read };
    for (const [k, f] of Object.entries(fields)) {
      const v = f.get();
      if (!(k in read) || !same(v, first[k])) next[k] = v;
    }
    return next;
  };
}

function ruleBlock(r, gone) {
  if (!Object.hasOwn(RULES, r.type)) {
    const node = el("div", { className: "rule" }, el("div", { className: "rule-head" }, el("h3", { text: "A rule this version cannot change" }), el("span", { className: "note mono", text: String(r.type) })));
    return { node, get: () => r };
  }
  const [words, build] = RULES[r.type];
  const fields = build(r);
  const node = el("div", { className: "rule" },
    el("div", { className: "rule-head" }, el("h3", { text: words }),
      el("c-iconbutton", { icon: "trash", label: `Remove: ${words}`, size: "small", onclick: () => gone(node) })),
    Object.values(fields).map((f) => f.node));
  const get = changed(r, fields);
  return { node, get: () => {
    try { return get(); } catch (e) { throw new Error(`${e.message} (${words})`); }
  } };
}

const ROLES = [["owner", "The owner"], ["manage", "Manage and up"], ["write", "Write and up"]];
function bypassBlock(b, gone) {
  const now = b.account ? "account" : b.role;
  // one account is shown where the set has one; none is chosen here until a
  // person can be picked by name
  const choices = b.account ? [...ROLES, ["account", "One named account"]] : ROLES.some(([v]) => v === now) ? ROLES : [...ROLES, [now, now]];
  const who = pick("Who", choices, now);
  const pulls = opt("Only by a pull request", b.pullsOnly);
  const node = el("div", { className: "rule bypass" }, who.node, pulls.node,
    el("c-iconbutton", { icon: "trash", label: "Remove who may bypass", size: "small", onclick: () => gone(node) }));
  // a bypass of one rule keeps naming that rule
  return { node, get: () => {
    const next = { ...b, pullsOnly: pulls.get() };
    if (who.get() !== now) { delete next.account; next.role = who.get(); }
    return next;
  } };
}

// what a set covers, as words: GitHub's two marks, and names that match
const DEFAULT = "~DEFAULT_BRANCH", ALL = "~ALL";
const every = (tags) => (tags ? "All tags" : "All branches");
export const covered = (names, tags) => names.map((n) => (n === DEFAULT ? "The default branch" : n === ALL ? every(tags) : n)).join(", ");
function cover(title, values, tags) {
  const main = opt("The default branch", values.includes(DEFAULT));
  const all = opt(every(tags), values.includes(ALL));
  const names = list("Names that match", values.filter((v) => v !== DEFAULT && v !== ALL));
  // a tag has no default, unless the set already says so
  const kind = (isTags) => { main.node.hidden = isTags && !values.includes(DEFAULT); all.node.update({ label: every(isTags) }); };
  main.node.hidden = tags && !values.includes(DEFAULT);
  return { node: el("div", { className: "rule-group" }, el("span", { text: title }), main.node, all.node, names.node), kind, get: () => {
    const next = [...(main.get() ? [DEFAULT] : []), ...(all.get() ? [ALL] : []), ...names.get()];
    return same([...next].sort(), [...values].sort()) ? values : next;
  } };
}

// what a saved set would let through that the one read refused. Only adding
// (a name covered, a rule) loosens nothing; a changed rule is taken as looser
export function loosened(was, now) {
  const strength = (e) => ["disabled", "evaluate", "active"].indexOf(e);
  const why = [];
  if (strength(now.enforcement) < strength(was.enforcement)) why.push("it is no longer enforced");
  if (now.tags !== was.tags || (!now.include.includes(ALL) && was.include.some((n) => !now.include.includes(n)))) why.push("it covers less");
  if (now.exclude.some((n) => !was.exclude.includes(n))) why.push("more is left out");
  const left = [...now.rules];
  const gone = was.rules.filter((r) => {
    const i = left.findIndex((x) => same(x, r));
    if (i >= 0) left.splice(i, 1);
    return i < 0;
  });
  for (const r of gone) why.push(`${left.some((x) => x.type === r.type) ? "changed" : "removed"}: ${RULES[r.type]?.[0] ?? r.type}`);
  if ((now.bypass ?? []).some((b) => !(was.bypass ?? []).some((a) => same(a, b)))) why.push("more may bypass it");
  return why;
}

const NEW = { name: "", tags: false, enforcement: "active", include: ["~DEFAULT_BRANCH"], exclude: [], rules: [], bypass: [] };
const WAYS = [["active", "Enforced"], ["evaluate", "Reported only"], ["disabled", "Off"]];

// one set to change: saved whole, `done` told when to go back to the list
function editor(host, repo, set, taken, done) {
  const fresh = !set;
  set ??= NEW;
  const name = input("Name", set.name, { maxlength: "100", readonly: !fresh });
  const way = pick("Enforcement", WAYS.some(([v]) => v === set.enforcement) ? WAYS : [...WAYS, [set.enforcement, set.enforcement]], set.enforcement);
  const include = cover("Covers", set.include, set.tags);
  const exclude = cover("Left out", set.exclude, set.tags);
  const kind = pick("For", [["branches", "Branches"], ["tags", "Tags"]], set.tags ? "tags" : "branches", (v) => { include.kind(v === "tags"); exclude.kind(v === "tags"); });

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

  const read = () => ({ ...set, name: name.get(), tags: kind.get() === "tags", enforcement: way.get(), include: include.get(), exclude: exclude.get(), rules: rules.get(), bypass: bypass.get() });
  const first = JSON.stringify(tried(read));
  const unsaved = () => JSON.stringify(tried(read)) !== first;

  const said = el("span", { className: "said", role: "alert" });
  const go = el("c-button", { type: "submit", label: fresh ? "Make the rule" : "Save" });
  const gone = fresh ? null : el("c-button", { variant: "danger", label: "Delete", onclick: () => confirmPopup({ title: `Delete ${set.name}?`, text: "What it refused is allowed again.", yes: "Delete",
    onyes: () => host.data.rulesetDelete(repo, set.name).then(() => done(`${set.name} is deleted`)).catch((e) => { says(said, e); }) }) });

  const form = el("form", { className: "card rule-edit", onsubmit: (e) => {
    e.preventDefault();
    let next;
    try { next = read(); } catch (err) { said.textContent = err.message; return; }
    if (!next.name) { said.textContent = "Give it a name"; return; }
    if (fresh && taken.includes(next.name)) { said.textContent = `There is already a rule called ${next.name}`; return; }
    const send = async () => {
      go.disabled = true;
      said.textContent = "";
      await host.data.rulesetSave(repo, next).then(() => { form.unsaved = null; done("Saved"); }).catch((err) => { says(said, err); go.disabled = false; });
    };
    const why = fresh ? [] : loosened(set, next);
    if (!why.length) return void send();
    confirmPopup({ title: `Loosen ${set.name}?`, text: `This may allow what the rule refused: ${why.join("; ")}.`, yes: "Save", onyes: send });
  } },
    name.node,
    el("div", { className: "rule-pair" }, el("span", {}, kind.node), el("span", {}, way.node)),
    include.node, exclude.node,
    el("h2", { text: "Rules" }), rules.box, adding,
    el("h2", { text: "Who may bypass" }), bypass.box,
    el("c-button", { className: "rule-add", variant: "secondary", label: "Add who may bypass", onclick: () => bypass.add({ role: "owner", pullsOnly: false }) }),
    said,
    el("div", { className: "buttons" }, go, el("c-button", { variant: "secondary", label: "Cancel", onclick: () => { if (!mayLeave(form, () => done(""))) done(""); } }), el("span", { className: "grow" }), gone));
  form.unsaved = unsaved;
  return form;
}

// Asks before changes under `root` are left, and `leave`s on yes. Answers
// whether it asked: with nothing changed the caller just goes
export function mayLeave(root, leave) {
  const form = root.classList.contains("rule-edit") ? root : root.querySelector(".rule-edit");
  if (!form?.unsaved?.()) return false;
  confirmPopup({ title: "Leave this rule?", text: "Your changes are not saved and will be lost.", yes: "Leave",
    onyes: async () => { form.unsaved = null; leave(); } });
  return true;
}

// the sets of a repository: the list, or one of them open
export function rulesPage(host, repo) {
  const body = el("div", { className: "rule-page" });
  const show = (sets, note) => {
    const open = (set) => body.replaceChildren(editor(host, repo, set, sets.map((s) => s.name), (said) => load(said)));
    body.replaceChildren(
      el("div", { className: "rule-bar" }, el("h1", { text: "Branch and tag rules" }), el("span", { className: "saved", role: "status", text: note }),
        el("c-button", { label: "New rule", onclick: () => open(null) })),
      el("div", { className: "card" }, sets.length ? sets.map((s) => el("div", { className: "setting" },
        el("h3", { text: s.name }),
        el("span", { className: "note", text: `${s.tags ? "Tags" : "Branches"}: ${covered(s.include, s.tags)}` }),
        el("c-badge", { text: WAYS.find(([v]) => v === s.enforcement)?.[1] ?? s.enforcement, tone: s.enforcement === "active" ? "green" : "grey" }),
        el("c-button", { variant: "secondary", label: "Edit", title: `Edit ${s.name}`, onclick: () => open(s) })))
        : el("div", { className: "setting" }, el("span", { className: "note", text: "No rules: every push you allow goes in." }))));
  };
  const load = (note = "") => host.data.rulesets(repo).then((r) => show(r.sets, note))
    .catch((e) => body.replaceChildren(says(el("p", { className: "said", role: "alert" }), e)));
  load();
  return body;
}

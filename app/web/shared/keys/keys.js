// The account's API keys (docs/design/limited-keys.md), whichever services
// they reach: one list and one form, for Settings, a bucket and a repository.
//   keyList({ bucket: "my-backups" })   the keys that reach it; none given: all
//   newKey({ repo: "garden" })          the form, with it chosen already
//   keysUse({ invoke, fail, when })     the shell's own, handed over by each screen before
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { adopt } from "../../kit/style.js";
import "../../kit/button.js";
import "../../kit/choice.js";
import "../../kit/codebox.js";
import "../../kit/field.js";
import "../../kit/notice.js";
import "../../kit/row.js";
import "../../kit/toggle.js";

adopt("keys", `
.key-list { display: flex; flex-direction: column; align-items: flex-start; gap: 12px; }
.key-list > :is(.card, .sect-head, c-empty) { width: 100%; }
.key-list c-row .meta { overflow-wrap: anywhere; white-space: pre-line; }
.key-form { display: flex; flex-direction: column; gap: 22px; }
.key-form fieldset { display: flex; flex-direction: column; gap: 12px; min-width: 0; margin: 0; padding: 0; border: 0; }
.key-form-more { display: flex; flex-direction: column; gap: 12px; }
.key-form legend { padding: 0 0 10px; font: 700 var(--t-md) var(--sans); }
.key-form .two { display: grid; grid-template-columns: minmax(0, 1fr) 200px; gap: 12px; }
.key-form .card { flex: none; }
.key-form .things { max-height: 224px; overflow-y: auto; }
.key-form c-row { min-height: 52px; padding: 8px 16px; flex-wrap: nowrap; }
.key-form c-search { width: auto; }
.key-made { display: flex; flex-direction: column; gap: 22px; }
.key-made section { display: flex; flex-direction: column; gap: 12px; }
.key-made h3 { margin: 0; font: 700 var(--t-md) var(--sans); }
.key-made .line { display: flex; flex-direction: column; gap: 4px; font-size: var(--t-sm); font-weight: 600; }
@media (max-width: 600px) { .key-form .two { grid-template-columns: minmax(0, 1fr); } }
`);

const DAY = 24 * 60 * 60;
// more things than this are searched
const MANY = 8;

const MAY = [
  { value: "read", label: "Read" },
  { value: "add", label: "Read and add" },
  { value: "change", label: "Read, add and replace" },
  { value: "everything", label: "Everything, delete too" },
];
// what the key also may in its repositories, each asked for by itself
const RIGHTS = [
  ["write", "Write", "Push commits and make branches. Without it the key only reads."],
  ["force", "Replace history", "Force-push"],
  ["delete", "Delete branches"],
  ["pulls", "Issues and pull requests", "Open, edit and comment. Never merge or approve."],
  ["releases", "Releases", "Publish and delete releases and their files."],
  ["packages", "Packages", "Publish and delete packages."],
  ["workflows", "Workflows", "Push changes to their files. They run with the repository's secrets."],
];
const NEEDS_WRITE = ["force", "delete"];

let app = null;
export const keysUse = (shell) => { app = shell; };

const EVENT = "commonty-keys";
// asked once for everything drawn at the same time
let asking = null;
export const keysNow = () => (asking ??= app.invoke("api_keys", { action: { do: "list" } }).finally(() => { asking = null; }));

// a change, shown wherever keys are listed
async function change(action) {
  const view = await app.invoke("api_keys", { action });
  window.dispatchEvent(new CustomEvent(EVENT, { detail: view }));
  return view;
}
// something the keys reach is gone or new
export const keysMoved = () => keysNow().then((view) => window.dispatchEvent(new CustomEvent(EVENT, { detail: view }))).catch(app.fail);

export function mayInBuckets(b) {
  const has = (a) => b.actions.includes(`bucket.${a}`);
  const words = [has("delete") ? "Everything" : has("overwrite") ? "Read, add and replace" : has("add") ? "Read and add" : "Read"];
  if (b.asks) words.push("asks before replacing or deleting");
  const under = b.under.filter((p) => p !== "*").map((p) => p.replace(/\*$/, ""));
  if (under.length) words.push(`only names starting with ${under.join(", ")}`);
  return words.join(", ");
}

export function mayInRepos(r) {
  const has = (a) => r.actions.includes(`repo.${a}`);
  return [has("push") ? "Read and write" : "Read", has("force-push") && "replace history", has("delete-branch") && "delete branches",
    has("open-pull") && "issues and pull requests", has("release") && "releases", has("package") && "packages", has("workflow") && "workflows"]
    .filter(Boolean).join(", ");
}

const things = (part, one, many) => (part.names === null ? `${part.reach} ${part.reach === 1 ? one : many}`
  : part.names.length ? part.names.join(", ") : `a ${one} that is gone`);

function row(k) {
  const ended = k.ends * 1000 <= Date.now();
  const reaches = [k.buckets && `${things(k.buckets, "bucket", "buckets")}: ${mayInBuckets(k.buckets)}`,
    k.repos && `${things(k.repos, "repository", "repositories")}: ${mayInRepos(k.repos)}`].filter(Boolean);
  const r = el("c-row", { icon: "recovery", title: k.name, danger: true, action2: "Replace",
    // nothing works with an ended one any more: it is only taken off the list
    ...(ended ? { action: "Remove", confirm: `Remove ${k.name}?`, badge: "Ended", badgeTone: "grey" }
      : { action: "Stop", confirm: `Programs using ${k.name} will stop working.` }),
    // a line for what it reaches of each service, and one for its use
    meta: `${reaches.join("\n")}\n${k.lastUsed ? `Used ${app.when(k.lastUsed)}` : "Never used"} · ${ended ? "ended" : "ends"} ${day(k.ends)}` });
  r.onaction = () => change({ do: "stop", id: k.id }).catch(app.fail);
  r.onaction2 = () => change({ do: "replace", id: k.id }).then(showSecret).catch(app.fail);
  return r;
}

const day = (secs) => new Date(secs * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });

export const reachesIt = (k, { bucket, repo }) => (bucket ? k.buckets?.names.includes(bucket) : repo ? k.repos?.names?.includes(repo) : true);

/** The keys that reach `only`, or all of them, with New key; drawn again at every change */
export function keyList(only = {}) {
  const box = el("div", { className: "key-list" });
  const all = !only.bucket && !only.repo;
  const add = (icon) => el("c-button", { label: "New key", icon, variant: "secondary", size: "small", onclick: () => newKey(only) });
  const draw = (view) => {
    const keys = view.keys.filter((k) => reachesIt(k, only));
    if (!keys.length && all) {
      box.replaceChildren(el("c-empty", { icon: "recovery", title: "No keys", action: el("c-button", { label: "New key", onclick: () => newKey(only) }) }));
      return;
    }
    const card = keys.length ? el("div", { className: "card rows" }, ...keys.map(row)) : null;
    // on their own page as every section there: what adds one stands beside its name
    const head = all ? el("div", { className: "sect-head" }, el("h2", { text: "Your keys" }), el("div", { className: "buttons" }, add())) : null;
    box.replaceChildren(...[head, card, all ? null : add("plus")].filter(Boolean));
  };
  const again = (e) => (box.isConnected ? draw(e.detail) : window.removeEventListener(EVENT, again));
  window.addEventListener(EVENT, again);
  const read = () => {
    box.replaceChildren(el("c-empty", { quiet: true, title: "Loading…" }));
    keysNow().then(draw).catch((e) => { box.replaceChildren(el("c-empty", { failure: e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: read }) })); });
  };
  read();
  return box;
}

// a switch on a row of its own
function choice(label, line, on = false) {
  const toggle = el("c-toggle", { label, checked: on });
  return { toggle, row: el("c-row", { icon: "recovery", title: label, meta: line ?? "", end: toggle }) };
}

// what the key reaches of one service: a switch a thing, and what is asked of
// the key there once one is on
function part(title, icon, names, chosen, ...more) {
  const all = names.map((name) => {
    const c = choice(name, "", name === chosen);
    c.row.icon = icon;
    return { name, ...c };
  }).sort((a, b) => Number(b.name === chosen) - Number(a.name === chosen));
  const asked = el("div", { className: "key-form-more" }, ...more);
  const picked = () => all.filter((t) => t.toggle.checked).map((t) => t.name);
  const show = () => { asked.hidden = !picked().length; };
  for (const t of all) t.toggle.addEventListener("change", show);
  const set = el("fieldset", { hidden: !names.length }, el("legend", { text: title }),
    names.length > MANY ? el("c-search", { label: `Search ${title.toLowerCase()}`, size: "small",
      oninput: (e) => { const w = String(e.detail).toLowerCase(); for (const t of all) t.row.hidden = !t.toggle.checked && !t.name.toLowerCase().includes(w); } }) : null,
    el("div", { className: "card rows things" }, ...all.map((t) => t.row)), asked);
  show();
  return { set, picked };
}

const iso = (ms) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

/** The form for a key: for buckets, repositories or both, `bucket` or `repo` chosen already */
export async function newKey({ bucket, repo } = {}) {
  let view;
  try { view = await keysNow(); } catch (e) { app.fail(e); return; }
  const now = Date.now();
  const name = el("c-field", { label: "Name", placeholder: "Backups", maxlength: 64, required: true });
  const ends = el("c-field", { label: "Ends", type: "date", required: true, min: iso(now), max: iso(now + 365 * DAY * 1000) });
  ends.value = iso(now + 30 * DAY * 1000);

  let may = "read";
  const uses = el("c-choice", { cols: 2, value: may, ariaLabel: "What it may do in the buckets", options: MAY });
  const under = el("c-field", { label: "Only names starting with", placeholder: "All", mono: true });
  const asks = choice("Ask before replacing or deleting");
  const askRow = el("div", { className: "card rows", hidden: true }, asks.row);
  uses.addEventListener("change", (e) => { may = e.detail; askRow.hidden = !["change", "everything"].includes(may); });
  const buckets = part("Buckets", "box", view.buckets, bucket, uses, askRow, under);

  const rights = RIGHTS.map(([key, label, line]) => ({ key, ...choice(label, line) }));
  const right = (key) => rights.find((r) => r.key === key);
  const follow = () => { for (const k of NEEDS_WRITE) right(k).row.hidden = !right("write").toggle.checked; };
  right("write").toggle.addEventListener("change", follow);
  follow();
  const repos = part("Repositories", "repo", view.repos, repo, el("div", { className: "card rows" }, ...rights.map((r) => r.row)));

  const problem = el("c-notice", { tone: "warn", hidden: true });
  // in the popup's foot, always in view, so outside the form
  const make = el("c-button", { label: "Make key", onclick: () => form.requestSubmit() });
  const none = !view.buckets.length && !view.repos.length;
  const form = el("form", { className: "key-form", noValidate: true }, el("div", { className: "two" }, name, ends),
    repo && !bucket ? [repos.set, buckets.set] : [buckets.set, repos.set], problem);
  form.addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target.matches("input") && !e.isComposing) { e.preventDefault(); form.requestSubmit(); } });
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (make.busy) return;
    problem.hidden = true;
    name.error = name.value.trim() ? null : "Give it a name";
    ends.error = ends.value ? null : "Choose a day";
    if (name.error || ends.error) { (name.error ? name : ends).focus(); return; }
    const inBuckets = buckets.picked(), inRepos = repos.picked(), write = right("write").toggle.checked;
    make.busy = true;
    try {
      const made = await change({ do: "key", name: name.value.trim(), ends: Math.floor(new Date(`${ends.value}T23:59:59`).getTime() / 1000),
        ...(inBuckets.length ? { buckets: { names: inBuckets, may, under: under.value, asks: !askRow.hidden && asks.toggle.checked } } : {}),
        ...(inRepos.length ? { repos: { names: inRepos, ...Object.fromEntries(rights.map((r) => [r.key, r.toggle.checked && (write || !NEEDS_WRITE.includes(r.key))])) } } : {}) });
      p.close();
      showSecret(made);
    } catch (err) { problem.failure = err; problem.hidden = false; problem.scrollIntoView({ block: "nearest" }); }
    finally { make.busy = false; }
  });
  const p = popup({ title: "New key", foot: none ? undefined : make, body: none ? el("c-empty", { icon: "recovery", title: "Nothing to reach yet", line: "A key is for your buckets and repositories. Make one of them first." }) : form });
}

// the one time the secret is here, with what each program is told
function showSecret(view) {
  const { key: { id, secret }, s3, git } = view.made;
  const key = view.keys.find((k) => k.id === id);
  const line = (label, value) => el("div", { className: "line" }, el("span", { text: label }), el("c-codebox", { value }));
  const repo = key?.repos?.names?.[0];
  const p = popup({ title: key?.name ?? "New key", foot: el("c-button", { label: "Done", onclick: () => p.close() }),
    body: el("div", { className: "key-made" },
      el("c-notice", { tone: "warn", text: "Copy the secret now: it is not shown again." }),
      s3 ? el("section", {}, el("h3", { text: "Buckets (S3)" }), line("Address", s3), line("Access key", id), line("Secret", secret)) : null,
      git ? el("section", {}, el("h3", { text: "Repositories (git)" }),
        line("Address", repo ? `${git}${repo}.git` : git), line("User name", id), line("Password", secret),
        line("For the commonty command", `export COMMONTY_KEY=${id}:${secret} COMMONTY_ADDRESS=${new URL(git).origin}`)) : null) });
}

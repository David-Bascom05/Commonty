// Git, Keys (docs/design/git.md, Programs): the limited keys programs on this
// computer give git. One list for the account's keys, and on a repository's
// settings the ones for it alone, its deploy keys. A secret is shown once
"use strict";

import { el, link } from "../../kit/dom.js";
import "../../kit/codebox.js";
import "../../kit/field.js";
import "../../kit/row.js";
import "../../kit/toggle.js";

const DAY = 24 * 60 * 60;

const date = (seconds) => new Date(seconds * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });

// what a key may do, in the words the switches use
export function may(actions) {
  const has = (a) => actions.includes(a);
  return [has("repo.push") ? "Read and write" : "Read", has("repo.force-push") && "replace history",
    has("repo.delete-branch") && "delete branches", has("repo.open-pull") && "issues and pull requests",
    has("repo.release") && "releases", has("repo.package") && "packages", has("repo.workflow") && "workflows"]
    .filter(Boolean).join(", ");
}

// the end of the chosen day, where this computer is
export const endOf = (day) => (day ? Math.floor(new Date(`${day}T23:59:59`).getTime() / 1000) : undefined);

const dayOf = (at) => {
  const d = new Date(at);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

// the one time the secret is here, with what to type
function made(view) {
  if (!view.made) return null;
  const key = view.keys.find((k) => k.id === view.made.id);
  const repo = key?.repos[0];
  const line = (label, value) => el("div", { className: "key-line" }, el("span", { text: label }), el("c-codebox", { value }));
  const url = repo ? `${view.address.replace("://", `://${view.made.id}@`)}${repo}.git` : null;
  return el("section", { className: "card set made" },
    el("h2", { text: "Your new key" }),
    el("p", { className: "note", text: "Copy the secret now: it is not shown again. Git asks for it as the password." }),
    line("Secret", view.made.secret),
    line("For the commonty command", `export COMMONTY_KEY=${view.made.id}:${view.made.secret} COMMONTY_ADDRESS=${new URL(view.address).origin}`),
    url ? line("Clone", `git clone ${url}`) : null,
    url ? line("In a copy you already have", `git remote add commonty ${url}`) : null,
    key?.repos.length > 1 ? el("p", { className: "note", text: `The same for ${key.repos.slice(1).join(", ")}, with its name.` }) : null);
}

function row(k, act, one) {
  const used = k.lastUsed ? `last used ${date(k.lastUsed)}` : "never used";
  const gone = k.ends * 1000 < Date.now();
  const repos = one ? "" : `${k.repos.join(", ") || "its repository is gone"} · `;
  const r = el("c-row", { icon: "key", title: k.name, action: "Revoke", danger: true, action2: "Replace",
    confirm: `Programs using ${k.name} will stop working.`,
    meta: `${repos}${may(k.actions)} · ${used} · ${gone ? "ended" : "ends"} ${date(k.ends)}` });
  r.onaction = () => act({ do: "stop", id: k.id });
  r.onaction2 = () => act({ do: "replace", id: k.id });
  return r;
}

const choose = (label, hint) => {
  const t = el("c-toggle", { label, checked: false });
  const line = el("div", { className: "key-switch" },
    el("span", {}, el("b", { text: label }), hint ? el("small", { text: hint }) : null), t);
  return [t, line];
};

// a new key: for the repositories chosen, or for `only` this one
function form(repos, only, act) {
  const name = el("c-field", { label: "Name", placeholder: "Build server", required: true });
  const chosen = only ? [] : repos.map((r) => [r, ...choose(r)]);
  const [write, writeLine] = choose("Write", "Push commits and make branches. Without it the key only reads.");
  const [force, forceLine] = choose("Replace history", "Force-push");
  const [remove, removeLine] = choose("Delete branches");
  const extras = [
    ["pulls", "Issues and pull requests", "Open, edit and comment. Never merge or approve."],
    ["releases", "Releases", "Publish and delete releases and their files."],
    ["packages", "Packages", "Publish and delete packages."],
    ["workflows", "Workflows", "Run them, and push changes to their files. They run with the repository's secrets."],
  ].map(([field, label, hint]) => [field, ...choose(label, hint)]);
  forceLine.hidden = removeLine.hidden = true;
  write.addEventListener("change", () => { forceLine.hidden = removeLine.hidden = !write.checked; });
  const ends = el("c-field", { label: "Ends", type: "date", required: true });
  ends.value = dayOf(Date.now() + 30 * DAY * 1000);
  const make = el("button", { type: "submit", className: "gbtn primary big", text: only ? "Add deploy key" : "Make key" });
  return el("form", { className: "key-form", onsubmit: async (e) => {
    e.preventDefault();
    make.disabled = true;
    const picked = only ? [only] : chosen.filter(([, t]) => t.checked).map(([r]) => r);
    await act({ do: "key", name: name.value.trim(), repos: picked, write: write.checked,
      force: write.checked && force.checked, delete: write.checked && remove.checked, ends: endOf(ends.value),
      ...Object.fromEntries(extras.map(([field, t]) => [field, t.checked])) });
    make.disabled = false;
  } }, name,
  only ? null : el("div", { className: "key-repos" }, el("span", { className: "label", text: "Repositories" }), ...chosen.map(([, , line]) => line)),
  writeLine, forceLine, removeLine, ...extras.map(([, , line]) => line), ends, el("div", { className: "buttons" }, make));
}

// the whole account's keys
export function keysPage(host, root) {
  const main = el("main", { className: "git-page narrow keys" });
  const top = el("div", { className: "keys-top" }, el("h1", { text: "Keys" }),
    el("p", { className: "note", text: "For programs on this computer that use git or the commonty command, such as a build server or an editor. They work while Commonty is unlocked." }));
  const body = el("div", { className: "keys-body" });
  main.append(top, body);
  root.append(main);
  const draw = (view) => {
    body.replaceChildren(...[
      made(view),
      view.keys.length ? el("div", { className: "card rows" }, ...view.keys.map((k) => row(k, act))) : el("p", { className: "note", text: "No keys yet." }),
      view.repos.length
        ? el("section", { className: "card set" }, el("h2", { text: "New key" }), form(view.repos, null, act))
        : el("p", { className: "note", text: "A key is for your repositories, and you have none." }),
    ].filter(Boolean));
  };
  const act = (action) => host.data.keys(action).then(draw).catch(host.fail);
  act({ do: "list" });
}

// on a repository's settings: the keys for it alone
export function deployKeys(host, repo, allKeys) {
  const body = el("div", { className: "keys-body" });
  const draw = (view) => {
    const its = view.keys.filter((k) => k.reach === 1 && k.repos[0] === repo);
    const also = view.keys.filter((k) => k.reach > 1 && k.repos.includes(repo)).length;
    body.replaceChildren(...[
      made(view),
      its.length ? el("div", { className: "card rows" }, ...its.map((k) => row(k, act, true))) : null,
      also ? el("p", { className: "note" }, `${also} of your other keys ${also === 1 ? "reaches" : "reach"} it too: `, link(allKeys, { text: "Keys" })) : null,
      form([], repo, act),
    ].filter(Boolean));
  };
  const act = (action) => host.data.keys(action).then(draw).catch(host.fail);
  act({ do: "list" });
  return el("section", { className: "card set deploy-keys" }, el("h2", { text: "Deploy keys" }),
    el("p", { className: "note", text: "A key for this repository only, for a server that builds or deploys it." }), body);
}

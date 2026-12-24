// Settings, Programs: every key a program holds, in one list, and the keys for
// git over HTTP on this computer (docs/design/git.md, Programs)
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, when } from "../../app.js";
import { keyRow } from "../files/buckets.js";

const git = (action) => invoke("git_keys", { action });

function may(actions) {
  const has = (a) => actions.includes(a);
  if (!has("push")) return "Read";
  const more = [has("force-push") && "replace history", has("delete-branch") && "delete branches"].filter(Boolean);
  return ["Read and push", ...more].join(", ");
}

function gitRow(k, done) {
  const used = k.lastUsed ? `used ${when(k.lastUsed)}` : "never used";
  const row = el("c-row", { icon: "key", title: k.name, action: "Stop", danger: true, action2: "Replace",
    confirm: `Programs using ${k.name} will stop working.`,
    meta: `${k.repos.join(", ") || "its repository is gone"} · ${may(k.actions)} · ${used} · ends ${when(k.ends, false)}` });
  row.onaction = async () => { try { done(await git({ do: "stop", id: k.id })); } catch (e) { fail(e); } };
  row.onaction2 = async () => { try { done(await git({ do: "replace", id: k.id })); } catch (e) { fail(e); } };
  return row;
}

function secretCard(address, made) {
  const line = (label, value) => el("div", { className: "bucket-line" }, el("span", { text: label }), el("c-codebox", { value }));
  return el("div", { className: "card-in bucket-made" },
    line("Address, then the repository's name and .git", address),
    line("User name", made.id), line("Password, shown only now", made.secret));
}

const toggle = (label) => {
  const t = el("c-toggle", { label, checked: false });
  return [t, el("div", { className: "switch-line" }, el("span", { text: label }), t)];
};

function keyForm(repos, done) {
  const name = el("c-field", { id: "git-key-name", label: "What it is for", placeholder: "Build server" });
  const chosen = repos.map((r) => [r, ...toggle(r)]);
  const [write, writeLine] = toggle("May push");
  const [force, forceLine] = toggle("May replace history");
  const [remove, removeLine] = toggle("May delete branches");
  return el("form", { className: "card-in", onsubmit: async (e) => {
    e.preventDefault();
    try {
      done(await git({ do: "key", name: name.value.trim(), repos: chosen.filter(([, t]) => t.checked).map(([r]) => r),
        write: write.checked, force: write.checked && force.checked, delete: write.checked && remove.checked }));
    } catch (err) { fail(err); }
  } }, name, el("b", { text: "Repositories" }), ...chosen.map(([, , line]) => line), writeLine, forceLine, removeLine,
  el("c-button", { label: "Make key", type: "submit", variant: "secondary", size: "small" }));
}

export function programsTab() {
  const list = el("section", { className: "sect" });
  const gitSect = el("section", { className: "sect buckets" });
  const draw = (view) => {
    list.replaceChildren(view.keys.length
      ? el("div", { className: "card rows" }, ...view.keys.map((k) => keyRow(k, draw)))
      : el("p", { className: "meta", text: "No program has a key for a bucket. Make one under Files, Buckets." }));
  };
  const drawGit = (view) => {
    gitSect.replaceChildren(
      el("h2", { text: "Git" }),
      el("p", { className: "meta", text: "For git on this computer, while Commonty is unlocked." }),
      ...(view.made ? [secretCard(view.address, view.made)] : []),
      ...(view.keys.length ? [el("div", { className: "card rows" }, ...view.keys.map((k) => gitRow(k, drawGit)))] : []),
      view.repos.length ? keyForm(view.repos, drawGit) : el("p", { className: "meta", text: "A key is for your repositories, and you have none." }));
  };
  invoke("buckets", { action: { do: "list" } }).then(draw).catch(fail);
  git({ do: "list" }).then(drawGit).catch(fail);
  return el("div", {}, list, gitSect);
}

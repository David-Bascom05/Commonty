// The issues of Projects linked to a pull request or a Git issue, beside its
// page: each opens there, and one more is linked (docs/design/projects.md,
// Integrations)
"use strict";

import { invoke, go, fail } from "../../app.js";
import { el } from "../../kit/dom.js";
import { appOn } from "../../apps.js";
import { currentSpace } from "../../space.js";

const ask = (action) => invoke("projects", { action });

// `mine`: only the member's own repositories are linked
export function linkedIssues(p, t, mine) {
  if (!mine || currentSpace()?.id || !appOn("projects")) return [];
  const pull = t.kind === "pull", on = { repo: `${p.owner}/${p.repo}`, [pull ? "pull" : "gitIssue"]: p.number };
  const list = el("div", { className: "linked" });
  const read = () => ask({ do: "linkedFromGit", ...on }).then((ans) => list.replaceChildren(...ans.issues.map(row)), fail);
  const row = (i) => el("div", { className: `linked-row${i.done ? " done" : ""}` },
    el("c-button", { label: `${i.key} ${i.title}`, variant: "quiet", size: "small", title: i.title, onclick: () => go("projects", { place: { kind: "issue", id: i.id } }) }),
    i.closes ? el("c-badge", { text: "Closes", tone: "grey", title: "Closed when this merges" }) : null,
    i.write ? el("c-iconbutton", { icon: "x", size: "small", label: `Remove the link to ${i.key}`, onclick: () => ask({ do: "unlink", id: i.link }).then(read, fail) }) : null);
  const add = el("c-button", { label: "Link issue", icon: "plus", variant: "quiet", size: "small", onclick: async () => {
    const { picker } = await import("../../kit/picker.js");
    const link = (issue, closes) => ask({ do: "linkFromGit", ...on, issue, closes }).then(read, fail);
    picker(add, { label: "Link issue", none: "No issue found",
      items: (text) => ask({ do: "pickIssues", text }).then((ans) => ans.issues.map((i) => ({ value: i.id, label: `${i.key} ${i.title}` }))),
      onpick: (issue) => {
        if (!pull) { link(issue, false); return; }
        setTimeout(() => picker(add, { label: "When it merges", items: [{ value: true, label: "Close the issue" }, { value: false, label: "Only link it" }], onpick: (closes) => link(issue, closes) }), 0);
      } });
  } });
  read();
  return [el("section", { className: "card tside linked-issues" }, el("h2", { text: "Projects" }), list, add)];
}

// Teams this person made that their list does not have (docs/design/projects.md,
// Teams not in your list): each with a way back, which the person asks for
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { spaceList } from "../../space.js";

let teams = null; // null: not asked yet

export const forgetAside = () => { teams = null; };

// asked once, behind the page; with no network it is asked at the next opening
export function lookAside(ask, draw) {
  if (teams) return;
  const mine = teams = [];
  ask({ do: "aside" }).then((a) => { if (teams === mine && a.teams?.length) { teams = a.teams; draw(); } }, () => { if (teams === mine) teams = null; });
}

export function asideRows({ ask, refresh, fail }) {
  if (!teams?.length) return [];
  const where = (t) => spaceList().find((s) => s.id === t.space)?.title ?? "its family or organisation";
  const back = (t) => confirmPopup({ title: `Put ${t.name} back?`, danger: false, yes: "Put back", text: `Everyone in ${where(t)} will see its issues, comments and projects.`,
    onyes: () => ask({ do: "putBack", team: t.id }).then(() => { teams = teams.filter((x) => x.id !== t.id); return refresh(); }).catch((e) => { fail(e); throw e; }) });
  return [el("div", { className: "pj-team", text: "Teams not in your list" }),
    ...teams.map((t) => el("div", { className: "pj-aside", dataset: { team: t.id } }, el("span", { className: "label", text: t.name, title: t.name }), el("c-button", { label: "Put back", variant: "quiet", size: "tiny", onclick: () => back(t) })))];
}

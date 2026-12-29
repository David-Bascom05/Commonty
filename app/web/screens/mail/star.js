// The star on a message: on its row, over it when it is open, and under
// "Starred" at the side. A conversation has one when any message of it does.
"use strict";

import { el, icon } from "../../kit/dom.js";

// index.rs, STARRED: with the space it is no label a person can type
export const STARRED = " starred";

const look = (on) => ({ title: on ? "Unstar" : "Star", icon: on ? "starred" : "star" });

// on a row, which is itself a button: `data-act` says what a press on it is
export const mark = (e) => el("span", { className: `star${e.starred ? " lit" : ""}`, title: look(e.starred).title, dataset: { act: "star" }, ariaHidden: "true" }, icon(look(e.starred).icon, 16));

// over the open message
export const button = (e, flip) => el("c-iconbutton", { icon: look(e.starred).icon, label: look(e.starred).title, className: `star${e.starred ? " lit" : ""}`, onclick: flip });

// A star for each of these, or off all of them when each has one: the message
// itself gets it, and it comes off every message of the conversation.
// `idsOf(e)`: its conversation; `open`: the entry of the open message, if any;
// `drawn()`: list and message drawn again; `behind(send, back)`: saved behind
// the window, and put back when that fails
export function flip(list, { idsOf, open, drawn, behind }) {
  const on = !list.every((e) => e.starred), these = on ? list.filter((e) => !e.starred) : list;
  const all = new Set([...these, ...(open && these.some((e) => idsOf(e).includes(open.id)) ? [open] : [])]);
  const show = (lit) => { for (const e of all) e.starred = lit; drawn(); };
  show(on);
  return behind({ do: "star", ids: on ? these.map((e) => e.id) : these.flatMap(idsOf), on }, () => show(!on));
}

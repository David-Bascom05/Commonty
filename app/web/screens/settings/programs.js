// Settings, Programs: every key a program holds, in one list
"use strict";

import { el } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import { invoke } from "../../app.js";
import { keyRow } from "../files/buckets.js";

export function programsTab() {
  const card = (...rows) => el("div", { className: "card rows" }, ...rows);
  const empty = (text) => el("div", { className: "empty", text });
  const list = el("section", { className: "sect" }, card(empty("Loading…")));
  const draw = (view) => {
    list.replaceChildren(card(...(view.keys.length ? view.keys.map((k) => keyRow(k, draw))
      : [empty("No program has a key. Make one under Files, Buckets.")])));
  };
  invoke("buckets", { action: { do: "list" } }).then(draw)
    .catch((e) => list.replaceChildren(card(says(empty(), `The keys could not be read: ${e}`))));
  return list;
}

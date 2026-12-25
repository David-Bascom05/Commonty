// Settings, Programs: every key a program holds, in one list
"use strict";

import { el } from "../../shared/kit/dom.js";
import { invoke, fail, when } from "../../app.js";
import { keyRow } from "../../shared/key/key.js";

const ask = (action) => invoke("buckets", { action });

export function programsTab() {
  const list = el("section", { className: "sect" });
  const draw = (view) => {
    list.replaceChildren(view.keys.length
      ? el("div", { className: "card rows" }, ...view.keys.map((k) => keyRow(k, { ask, done: draw, when, fail })))
      : el("p", { className: "meta", text: "No program has a key. Make one under Files, Buckets." }));
  };
  ask({ do: "list" }).then(draw).catch(fail);
  return list;
}

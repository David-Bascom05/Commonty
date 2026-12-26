// Settings, Programs: every key a program holds, in one list
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import { keyRow } from "../files/buckets.js";

export function programsTab() {
  const list = el("section", { className: "sect" });
  const draw = (view) => {
    list.replaceChildren(view.keys.length
      ? el("div", { className: "card rows" }, ...view.keys.map((k) => keyRow(k, draw)))
      : el("p", { className: "meta", text: "No program has a key. Make one under Files, Buckets." }));
  };
  invoke("buckets", { action: { do: "list" } }).then(draw).catch(fail);
  return el("c-sections", { className: "tab" }, list);
}

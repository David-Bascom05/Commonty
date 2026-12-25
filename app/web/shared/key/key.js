// A program's key to a bucket (docs/design/buckets.md)
"use strict";

import { el } from "../kit/dom.js";
import "../kit/row.js";

export const MAY = [
  { value: "read", label: "Read" },
  { value: "add", label: "Read and add" },
  { value: "change", label: "Read, add and replace" },
  { value: "everything", label: "Everything, delete too" },
];

const may = (actions) => MAY[[3, 4, 5, 6].indexOf(actions.length)]?.label ?? "";

// `k`'s row: what it may, when it was used, replaced or stopped in one press.
// `ask` sends an order and answers with the keys as they are then, for `done`;
// `secret` gets a replaced key's new secret; `when` writes a time, `fail` says why not
export function keyRow(k, { ask, done, secret, when, fail }) {
  const used = k.last_used ? `used ${when(k.last_used)}` : "never used";
  const row = el("c-row", { icon: "key", title: k.name, action: "Stop", danger: true, action2: "Replace",
    confirm: `Programs using ${k.name} will stop working.`,
    meta: `${k.bucket ?? ""} · ${may(k.actions)} · ${used} · ends ${when(k.ends, false)}` });
  row.onaction = async () => { try { done(await ask({ do: "stop", id: k.id })); } catch (e) { fail(e); } };
  row.onaction2 = async () => { try { const v = await ask({ do: "replace", id: k.id }); done(v); secret?.(v.made); } catch (e) { fail(e); } };
  return row;
}

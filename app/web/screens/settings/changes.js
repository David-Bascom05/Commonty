// What the apps keep in the person's records on this device (docs/design/
// records.md, What a screen must show): only what the person should know of,
// so that on most days there is nothing here
"use strict";

import { el } from "../../kit/dom.js";
import { fail, invoke } from "../../app.js";
import { byKey } from "../../apps.js";

const many = (n, one, more) => (n === 1 ? `1 ${one}` : `${n.toLocaleString()} ${more}`);

export function keptChanges(section, rows) {
  const box = el("div", { className: "kept-changes", hidden: true });
  let as = "";
  const does = (what) => () => invoke("records", { action: { do: what } }).then(draw, fail);
  function draw(r) {
    const said = JSON.stringify(r);
    // left as it is while it says the same: a press on it is not lost
    if (said === as) return;
    as = said;
    const list = [
      r.closed ? el("c-row", { icon: "warn", title: "Changes on this device can't be read", badge: "Damaged", badgeTone: "amber",
        meta: "Repair keeps what can be read, and your boxes send the rest again.", action: "Repair", onaction: does("recover") }) : null,
      r.lost ? el("c-row", { icon: "warn", title: "Some changes could not be repaired", meta: "What your boxes have comes back. Check what you changed last." }) : null,
      r.withheld ? el("c-row", { icon: "clock", title: "Something is missing", meta: r.withheld }) : null,
      r.unsent.length ? el("c-row", { icon: "warn", title: `${many(r.unsent.reduce((n, u) => n + u.count, 0), "change", "changes")} not kept`,
        meta: `${r.unsent.map((u) => byKey(u.app)?.name ?? u.app).join(", ")}: this device was away too long. Make them again if you still want them.`, action: "Done", onaction: does("dismiss") }) : null,
      r.noBox ? el("c-row", { icon: "box", title: "Your boxes are too old for some changes", meta: "Update a box. Until then they stay on this device." }) : null,
      r.here ? el("c-row", { icon: "upload", title: many(r.here, "change is", "changes are") + " only on this device" }) : null,
    ].filter(Boolean);
    box.hidden = !list.length;
    box.replaceChildren(...(list.length ? [section("Changes", rows(...list))] : []));
  }
  const again = () => setTimeout(() => { if (box.isConnected) invoke("records", { action: { do: "shown" } }).then(draw, () => {}).finally(again); }, 3000);
  invoke("records", { action: { do: "shown" } }).then(draw, fail).finally(again);
  return box;
}

// What is kept on this device, whichever app it is of: how large it is, how
// far it has come, and letting go of it
"use strict";

import { el } from "../../kit/dom.js";
import { fail, size, status } from "../../app.js";
import { catalog } from "../../apps.js";
import * as here from "../../here.js";

export function keptHere(section, rows, toggle) {
  const box = el("div", { className: "kept-here" });
  const made = new Map();
  const row = (t) => {
    const key = `${t.app}\n${t.id}`;
    if (!made.has(key)) made.set(key, el("c-row", { icon: catalog.find((a) => a.key === t.app)?.icon ?? "file", action: "Stop keeping", onaction: () => here.letGo([t]) }));
    const e = made.get(key), all = here.whole(t);
    const said = { title: t.title, meta: t.bytes === null ? "" : all ? size(t.bytes) : `${size(t.have)} of ${size(t.bytes)}`, badge: t.gone ? "Deleted" : all ? "" : "Coming", badgeTone: "grey" };
    // left as it is while it says the same: a press on it is not lost
    const as = JSON.stringify(said);
    if (e.as !== as) { e.as = as; e.update(said); }
    return e;
  };
  const mobile = status?.canScan ? el("c-row", { icon: "phone", title: "Use mobile data for it", end: toggle("Use mobile data for what is kept", status.settings.keepMobile, "keepMobile") }) : null;
  const waits = el("c-row", { icon: "clock" });
  const draw = () => {
    const now = here.kept(), w = here.why(now?.waits), [title, meta = ""] = w.split(": ");
    box.hidden = !now?.things.length && !mobile;
    if (w && waits.as !== w) { waits.as = w; waits.update({ title, meta }); }
    const want = [w ? waits : null, ...(now?.things ?? []).map(row), mobile].filter(Boolean);
    const list = box.querySelector(".rows");
    if (!list) box.replaceChildren(section("Kept on this device", rows(...want)));
    else if (list.children.length !== want.length || want.some((e, i) => e !== list.children[i])) list.replaceChildren(...want);
  };
  const stop = here.watch(() => (box.isConnected ? draw() : stop()));
  draw();
  here.read().then(draw, fail);
  return box;
}

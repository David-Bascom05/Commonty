// The private network while Commonty is locked (docs/design/network-locked.md):
// the switch under this device in Settings, what stays open with it, and the
// one time it is said
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail, refresh, status } from "../../app.js";

const ask = (action) => invoke("network", { action });
const LABEL = "Keep the private network on while locked";

const names = (all) => (all.length < 2 ? all.join("") : `${all.slice(0, -1).join(", ")} and ${all[all.length - 1]}`);

function stateOf(s) {
  const l = s.locked;
  if (!l.on) return "It ends when Commonty locks";
  if (l.waits.length) return `Starts when ${names(l.waits)} ${l.waits.length > 1 ? "have" : "has"} updated`;
  if (l.why) return `Not started: ${l.why}`;
  if (!l.started) return "Starting";
  return [s.system && !s.appOnly ? "Everyone who uses this computer reaches your network" : "", l.untilRestart ? "Until this computer restarts" : ""].filter(Boolean).join(" · ") || undefined;
}

function toggle(on, done) {
  const t = el("c-toggle", { label: LABEL, checked: on });
  t.addEventListener("change", async (e) => {
    try { await ask({ do: "stays", on: e.detail }); await refresh(); done?.(); }
    catch (err) { t.checked = !e.detail; fail(err); }
  });
  return t;
}

/** The rows under this device's own; none where this device cannot */
export function networkStays() {
  const body = el("div", { className: "network-stays" });
  let shown = "", again = 0;
  const draw = async () => {
    clearTimeout(again);
    let s;
    try { s = await ask({ do: "status" }); }
    catch { return; }
    if (!s?.locked?.offered) return;
    const open = s.forwards.filter((f) => f.stays);
    const now = JSON.stringify([s.locked, s.system, open]);
    // drawn again only when something changed: the switch keeps its focus
    if (now !== shown) {
      shown = now;
      body.replaceChildren(
        el("c-row", { icon: "globe", title: LABEL, meta: stateOf(s), end: toggle(s.locked.on, draw) }),
        ...open.map((f) => {
          const row = el("c-row", { icon: "globe", title: `127.0.0.1:${f.local} to ${f.name}, port ${f.port}`, meta: "Stays open while locked", action: "Remove", danger: true, confirm: "Stop this forward?" });
          row.onaction = async () => { try { await ask({ do: "unforward", local: f.local }); await draw(); } catch (e) { fail(e); } };
          return row;
        }));
    }
    if (s.locked.on && !s.locked.started) again = setTimeout(() => { if (body.isConnected) draw(); }, 5000);
  };
  draw();
  return body;
}

let telling = false;
/** Once to a person, on whichever of their devices it starts first */
export function tellNetworkStays() {
  if (telling || !status?.networkTell) return;
  telling = true;
  popup({
    title: "Private network", className: "small",
    body: el("div", { className: "network-told" },
      el("p", { className: "c-popup-text", text: "Your private network now stays on while Commonty is locked." }),
      el("div", { className: "card rows" }, el("c-row", { icon: "globe", title: LABEL, end: toggle(true) }))),
    onclose: () => ask({ do: "staysTold" }).then(refresh).catch(fail).finally(() => { telling = false; }),
  });
}

// Settings, Status (docs/design/uptime.md): how the services are, the person's
// own computers and game servers, and which of them to be told about; for an
// admin, the boxes. What this device kept shows at once, asked again behind it
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, settingsWrite, status } from "../../app.js";
import { read } from "../../status/view.js";
import { healthPage, statusPage } from "../../status/page.js";
import { fromLists } from "../../status/things.js";

const ask = (what) => invoke("service_status", { action: { do: what } });
// what was last shown this sitting, so the tab draws whole when opened again
const last = { view: null, things: [], health: null };

export function statusTab() {
  const page = el("div", {});
  const boxes = el("div", {});
  const alerts = { ...(status.settings?.statusAlerts ?? {}) };
  const change = async (kind, on) => {
    alerts[kind] = on;
    try {
      await settingsWrite(() => invoke("set_setting", { name: "statusAlerts", value: { [kind]: on } }));
    } catch (e) { fail(e); }
  };
  const draw = () => {
    page.replaceChildren(statusPage(last.view, { things: last.things, alerts, change }));
    boxes.replaceChildren(...(last.health ? [healthPage(last.health)] : []));
  };
  draw();
  const take = (v) => {
    const view = read(v);
    if (view) { last.view = view; draw(); }
  };
  ask("kept").then(take).then(() => ask("fetch")).then(take).catch(() => {});
  Promise.all([
    invoke("computers", { action: { do: "known" } }).catch(() => null),
    invoke("games", { action: { do: "servers" } }).catch(() => null),
  ]).then(([computers, games]) => { last.things = fromLists(computers, games); draw(); });
  if (status.account?.admin) ask("health").then((h) => { last.health = h; draw(); }).catch(() => {});
  return el("div", { className: "tab status-tab" }, page, boxes);
}

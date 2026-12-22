// Status (docs/design/uptime.md), from the menu under the person's picture:
// how the services are, the person's own computers and game servers, and which
// of them to be told about. What this device kept shows at once, asked again
// behind it. Not an app: no tile on Home
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, settingsWrite, status, heard } from "../../app.js";
import { read } from "../../status/view.js";
import { healthPage, statusPage } from "../../status/page.js";
import { fromLists } from "../../status/things.js";

const ask = (what) => invoke("service_status", { action: { do: what } });
// what was last shown this sitting, so the page draws whole when opened again
const last = { view: null, things: [], health: null };

function statusScreen() {
  const page = el("div", {});
  const alerts = { ...(status.settings?.statusAlerts ?? {}) };
  const change = async (kind, on) => {
    alerts[kind] = on;
    try {
      await settingsWrite(() => invoke("set_setting", { name: "statusAlerts", value: { [kind]: on } }));
    } catch (e) { fail(e); }
  };
  const draw = () => page.replaceChildren(statusPage(last.view, { things: last.things, alerts, change }));
  draw();
  const take = (v) => {
    const view = read(v);
    if (view) { last.view = view; draw(); heard(view); }
  };
  ask("kept").then(take).then(() => ask("fetch")).then(take).catch(() => {});
  Promise.all([
    invoke("computers", { action: { do: "known" } }).catch(() => null),
    invoke("games", { action: { do: "servers" } }).catch(() => null),
  ]).then(([computers, games]) => { last.things = fromLists(computers, games); draw(); });
  return el("div", { className: "status-screen" }, el("h1", { className: "page-title", text: "Status" }), page);
}

export const screens = {
  status: { frame: "app", service: "Status", search: false, sub: true, render: statusScreen },
};

// Settings, Admin: each box and each service's errors
export function boxHealth() {
  const box = el("div", { className: "box-health" });
  const draw = () => box.replaceChildren(...(last.health ? [healthPage(last.health)] : []));
  draw();
  ask("health").then((h) => { last.health = h; draw(); }).catch((e) => {
    if (!last.health) box.replaceChildren(el("p", { className: "st-none", text: String(e) }));
  });
  return box;
}

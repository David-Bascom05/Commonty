// Status (docs/design/uptime.md), from the menu under the person's picture:
// how the services are, the person's own computers and game servers, and which
// of them to be told about. What this device kept shows at once, asked again
// behind it. Not an app: no tile on Home
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, settingsWrite, status, heard } from "../../app.js";
import { STALE, unreadable } from "../../status/view.js";
import { PROBLEMS, problemOf } from "../../status/problem.js";
import { healthPage, statusPage } from "../../status/page.js";
import { fromLists } from "../../status/things.js";

const ask = (what) => invoke("service_status", { action: { do: what } });
// why the page is not right, into the app's log
const note = (reason) => {
  invoke("service_status", { action: { do: "note", reason: String(reason).slice(0, 500) } }).catch(() => {});
};
// a command the window cannot call gives no answer at all: not waited for long
// (the app gives its own fetch 10 seconds)
const LIMIT = 15000;
const answered = (what) => new Promise((done, failed) => {
  const late = setTimeout(() => failed(new Error(`the app gave no answer to ${what}`)), LIMIT);
  ask(what).then(done, failed).finally(() => clearTimeout(late));
});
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
  let problem = null;
  const fault = (e) => {
    note(`page fault: ${e?.stack ?? e}`);
    page.replaceChildren(el("p", { className: "st-none", text: PROBLEMS.fault }));
  };
  const draw = () => {
    try { page.replaceChildren(statusPage(last.view, { things: last.things, alerts, change, problem })); }
    catch (e) { fault(e); }
  };
  draw();
  // an answer the page can read is shown; says why when it cannot
  const take = (v, from) => {
    const why = unreadable(v);
    if (why !== null) {
      note(`${from} answer refused: ${why}`);
      return false;
    }
    last.view = v;
    heard(v);
    return true;
  };
  answered("kept")
    .then((v) => { if (v !== null) { take(v, "kept"); draw(); } })
    .catch((e) => note(`kept answer not read: ${e}`))
    .then(() => answered("fetch"))
    .then((v) => {
      if (!take(v, "fetched")) problem = "refused";
      else if (Date.now() / 1000 - v.at > STALE) {
        problem = "old";
        note(`fetched answer is from ${new Date(v.at * 1000).toISOString()}`);
      }
      draw();
    }, (e) => {
      problem = problemOf(e);
      note(e);
      draw();
    })
    .catch(fault);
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
    note(`box health: ${e?.stack ?? e}`);
    if (!last.health) box.replaceChildren(el("p", { className: "st-none", text: String(e) }));
  });
  return box;
}

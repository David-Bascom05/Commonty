// Status (docs/design/uptime.md), from the menu under the person's picture.
// What this device kept shows at once, asked again behind it. Not an app: no
// tile on Home
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { view } from "../../status/answer.js";
import { clock, date, h, headline, incidentList, METHOD, serviceRows } from "../../status/view.js";

const PROBLEMS = {
  offline: "No connection to the status page.",
  refused: "The status page’s answer was refused.",
  fault: "Something in this page went wrong.",
};
const FROM_BOXES = "The status page cannot be reached. This is what your boxes see now.";
const ask = (what, more = {}) => invoke("service_status", { action: { do: what, ...more } });
// why the page is not right, into the app's log
const note = (reason) => ask("note", { reason: String(reason).slice(0, 500) }).catch(() => {}); // the log cannot be written: there is nowhere left to say it
// what was last shown this sitting, so the page draws whole when opened again
let last = null;

function draw(v, problem, fromBoxes) {
  const top = [];
  if (fromBoxes) top.push(h("p", { class: "st-none", text: FROM_BOXES }));
  else if (problem || !v) top.push(h("p", { class: "st-none", text: PROBLEMS[problem] ?? "Asking for status…" }));
  if (v) {
    const head = headline(v);
    top.push(h("div", { class: `st-head ${head.tone}` }, h("span", { class: "st-dot", "aria-hidden": "true" }), h("h2", { text: head.words })),
      // a kept answer says how old it is once that is more than a few minutes
      ...(Date.now() / 1000 - v.at > 300 ? [h("p", { class: "st-age", text: `As of ${date(v.at)}, ${clock(v.at)}` })] : []),
      serviceRows(v), h("p", { class: "st-method", text: METHOD }),
      h("h2", { class: "st-h", text: "Past incidents" }), incidentList(v));
  }
  return h("div", { class: "st-page" }, ...top);
}

function statusScreen() {
  const page = el("div", {});
  let problem = null;
  let fromBoxes = false;
  const show = () => page.replaceChildren(draw(last, problem, fromBoxes));
  const take = (answer) => {
    const v = view(answer);
    if (v) last = v;
    return v;
  };
  show();
  ask("kept")
    .then((v) => { if (v !== null) { take(v); show(); } })
    .then(() => ask("fetch"))
    .then((v) => {
      if (!take(v)) { problem = "refused"; note("fetched answer refused: not one the page reads"); }
    }, (e) => {
      const kind = String(e?.message ?? e).split(":")[0];
      problem = kind in PROBLEMS ? kind : "fault";
      note(e);
    })
    .then(show)
    // without the status page, the boxes are asked directly
    .then(async () => {
      if (problem !== "offline") return;
      const seen = await ask("boxes");
      if (seen !== null && take(seen)) { fromBoxes = true; show(); }
    })
    .catch((e) => {
      note(`page fault: ${e?.stack ?? e}`);
      page.replaceChildren(el("p", { className: "st-none", text: PROBLEMS.fault }));
    });
  return el("div", { className: "status-screen" }, el("h1", { className: "page-title", text: "Status" }), page);
}

export const screens = {
  status: { frame: "app", service: "Status", search: false, sub: true, render: statusScreen },
};

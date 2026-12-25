// Crash reports (docs/design/app.md, Crash reports): a report waiting is
// shown exactly as it would go, with Don't send, Send and Always send
"use strict";

import { el } from "./shared/kit/dom.js";
import { popup } from "./shared/kit/popup.js";

let open = false;
// the popup showing: a screen drawn over it takes it away, and it is asked again
let shown = null;
// closed with its X: not asked again until the app starts again
let later = false;

export async function askCrash(invoke, status, toast) {
  if (shown && !shown.el.isConnected) { shown = null; open = false; }
  if (open || later || !status?.crashWaiting) return;
  open = true;
  let next = null;
  try { next = await invoke("crash", { action: { do: "next" } }); } catch { next = null; }
  if (!next) { open = false; return; }
  let decided = false;
  const answer = async (what, button) => {
    for (const b of p.el.querySelectorAll("button")) b.disabled = true;
    try {
      const r = await invoke("crash", { action: { do: what, id: next.id } });
      decided = true;
      p.close();
      if (what !== "discard") toast(what === "always" ? "Crash reports will be sent without asking" : "Crash report sent");
      open = false;
      if (r?.left) askCrash(invoke, { crashWaiting: r.left }, toast);
    } catch (e) {
      toast(e, "error");
      for (const b of p.el.querySelectorAll("button")) b.disabled = false;
      button.focus();
    }
  };
  const no = el("button", { type: "button", className: "c-btn quiet", text: "Don't send", onclick: () => answer("discard", no) });
  const always = el("button", { type: "button", className: "c-btn quiet", text: "Always send", onclick: () => answer("always", always) });
  const send = el("button", { type: "button", className: "c-btn primary", text: "Send", onclick: () => answer("send", send) });
  const p = shown = popup({
    title: "Send a crash report?",
    className: "crash-ask",
    body: el("div", {},
      el("p", { className: "c-popup-text", text: "Something in Commonty failed. This is everything the report would send:" }),
      el("pre", { className: "crash-report", tabIndex: 0, text: next.report })),
    foot: [no, always, send],
    // an older popup a screen took away closes on the next key: not this one
    onclose: () => { if (shown !== p) return; if (!decided) later = true; open = false; shown = null; },
  });
  send.focus();
}

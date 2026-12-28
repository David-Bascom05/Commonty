// What runs on a computer, opened here (app/computers/src/reach.rs): what
// listens on it, each put on this device's own address when it is opened.
// It stays open until the person disconnects or the app locks
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail, toast } from "../../app.js";

const ask = (action) => invoke("computers", { action });
const SECURE = [443, 8443];
const address = (port, here) => `${SECURE.includes(port) ? "https" : "http"}://localhost:${here}`;

export function reachPopup(c) {
  let there = false, open = true, was = "", timer = 0;
  const box = el("div", { className: "cp-reach" });
  const number = el("c-field", { label: "Another port", type: "number", inputmode: "numeric", min: 1, max: 65535, mono: true, oninput: () => { if (number.error) number.error = null; } });
  const by = el("form", { className: "cp-reach-by", hidden: true, onsubmit: (e) => { e.preventDefault(); typed(); } }, number, el("c-button", { label: "Open", variant: "secondary", onclick: () => typed() }),
    el("button", { type: "submit", hidden: true })); // Enter opens it; nobody sees this one
  const off = el("c-button", { label: "Disconnect", variant: "quiet", hidden: true, onclick: () => ask({ do: "reachEnd", id: c.id }).then(() => p.close(), fail) });

  const start = (port) => invoke("computer_open", { id: c.id, port }).then(() => look(), (e) => fail(`Could not open it: ${e}`));
  const copy = async (port) => {
    let here;
    try { ({ here } = await ask({ do: "reachOpen", id: c.id, port })); } catch (e) { fail(`Could not open it: ${e}`); return; }
    try { await navigator.clipboard.writeText(`localhost:${here}`); toast(`Copied localhost:${here}`); } catch { fail("Could not copy"); }
    look();
  };
  const typed = () => {
    const port = Number(number.value);
    if (!Number.isInteger(port) || port < 1 || port > 65535) { number.error = "A port is a number up to 65535"; return; }
    start(port);
  };

  const row = ({ port, name, here }) => el("c-row", { icon: "globe", title: name ?? `Port ${port}`,
    meta: [name ? `Port ${port}` : null, here ? address(port, here) : null].filter(Boolean).join(" · "),
    end: el("span", { className: "cp-acts" }, el("c-button", { label: "Open", size: "small", variant: "secondary", onclick: () => start(port) }),
      el("c-iconbutton", { icon: "copy", label: "Copy address", onclick: () => copy(port) })) });
  const draw = (v) => {
    there = Boolean(v.ports);
    by.hidden = off.hidden = !there;
    box.replaceChildren(!there ? el("p", { className: "cp-quiet", role: "status" }, el("span", { className: "c-spin", ariaHidden: "true" }), " Connecting…")
      : v.ports.length ? el("div", { className: "card rows" }, ...v.ports.map(row)) : el("p", { className: "cp-quiet", text: "Nothing is running on it that can be opened" }));
  };
  const look = async () => {
    clearTimeout(timer);
    let v;
    try { v = await ask({ do: "reach", id: c.id }); } catch (e) {
      if (!open) return;
      there = false;
      was = "";
      by.hidden = off.hidden = true;
      box.replaceChildren(el("c-notice", { tone: "warn", failure: e }), el("c-button", { label: "Try again", onclick: () => { draw({}); look(); } }));
      return;
    }
    // closed before it was there: nobody waits for it
    if (!open) { if (!v.ports) ask({ do: "reachEnd", id: c.id }).catch(fail); return; }
    const now = JSON.stringify(v);
    if (now !== was) { was = now; draw(v); }
    clearTimeout(timer);
    timer = setTimeout(look, v.ports ? 3000 : 1000);
  };
  import("../../kit/iconbutton.js").catch(fail); // read when first needed
  const p = popup({ title: `Open from ${c.name}`, className: "cp-reach-pop", body: el("div", {}, box, by),
    foot: [off, el("c-button", { label: "Done", variant: "primary", onclick: () => p.close() })],
    onclose: () => { open = false; clearTimeout(timer); if (!there) ask({ do: "reachEnd", id: c.id }).catch(() => {}); } }); // a lock has ended it already
  draw({});
  look();
  return p;
}

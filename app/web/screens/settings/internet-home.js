// Internet through home (docs/design/network-way-out.md): which boxes let
// this account's devices use their internet, and this device going through one
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, refresh, size } from "../../app.js";

const ask = (action) => invoke("network", { action });

/** How it goes, in the page's words and the banner's */
export function goes(now) {
  const name = now.name ?? "Your box";
  return {
    through: "All of this device's internet goes this way",
    noDirect: `This network allows no direct connection to ${now.name ?? "your box"}. Internet through home does not work here.`,
    notHere: `${name} does not carry this device. Internet is stopped.`,
  }[now.is] ?? `${name} does not answer. Internet is stopped.`;
}

function toggle(label, on, act, redraw, more = {}) {
  const t = el("c-toggle", { label, checked: on, ...more });
  t.addEventListener("change", async (e) => {
    t.disabled = true;
    try { await act(e.detail); await refresh(); }
    catch (err) { t.checked = !e.detail; fail(err); }
    t.disabled = Boolean(more.disabled);
    redraw();
  });
  return t;
}

function boxRow(b, redraw) {
  const label = `Let my devices use ${b.name}'s internet`;
  const used = [b.devices ? `${b.devices} ${b.devices === 1 ? "device uses" : "devices use"} it now` : "", b.today ? `${size(b.today)} today` : ""].filter(Boolean).join(" · ");
  // before it is switched on: whose connection it is
  const meta = b.on ? used || undefined : "Sites see this home's address, and complaints reach whoever has the internet contract there.";
  return el("c-row", { icon: "box", title: label, meta, dataset: { wayBox: b.key }, end: toggle(label, b.on, (on) => ask({ do: "wayOutAllow", box: b.key, on }), redraw) });
}

function hereRow(b, s, redraw) {
  const now = s.now?.box === b.key ? s.now : null;
  const label = `This device's internet through ${b.name}`;
  const meta = now ? goes(now) : s.up ? "A virtual machine that is on this network by itself does not go this way" : "Needs your private network to stay on while locked";
  return el("c-row", { icon: now && now.is !== "through" ? "warn" : "globe", title: label, meta, dataset: { wayHere: b.key },
    end: toggle(label, Boolean(now), (on) => ask({ do: "wayOut", box: on ? b.key : null }), redraw, { disabled: !now && !s.up }) });
}

/** Nothing is shown while no box of the account offers it */
export function internetHome() {
  const body = el("div", { className: "internet-home" });
  let shown = "", again = 0;
  const draw = async () => {
    clearTimeout(again);
    let s;
    try { s = await ask({ do: "wayOuts" }); }
    catch { return; }
    const boxes = s?.boxes ?? [];
    // one that is away, or was switched off there, is still the way it goes
    const here = boxes.filter((b) => b.on || s.now?.box === b.key);
    if (s?.now && !here.some((b) => b.key === s.now.box)) here.push({ key: s.now.box, name: s.now.name ?? "your box" });
    const now = JSON.stringify(s && [s.offered, s.up, s.now, boxes]);
    // drawn again only when something changed: a switch keeps its focus
    if (now !== shown) {
      shown = now;
      const rows = [...boxes.map((b) => boxRow(b, draw)), ...(s.offered || s.now ? here.map((b) => hereRow(b, s, draw)) : [])];
      body.replaceChildren(...(rows.length ? [el("section", { className: "sect" }, el("h2", { text: "Internet through home" }), el("div", { className: "card rows" }, ...rows))] : []));
    }
    again = setTimeout(() => { if (body.isConnected) draw(); }, s?.asking || s?.now ? 2000 : 20000);
  };
  draw();
  return body;
}

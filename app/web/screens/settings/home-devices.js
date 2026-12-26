// Devices at home (docs/design/compute.md): what stands in the homes the
// account's boxes are in, looked at when the person asks, each device
// switched on for their own devices or off
"use strict";

import { el } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import { invoke, fail } from "../../app.js";

const ask = (action) => invoke("network", { action });
const icons = { printer: "printer", nas: "box", camera: "camera", tv: "cast", router: "globe" };
const kinds = { printer: "Printer", nas: "NAS", camera: "Camera", tv: "TV", router: "Router" };
// what the last look at each home found, while the app is open
const looked = new Map();

function deviceRow(box, d, on, redraw) {
  const kind = kinds[d.kind];
  const title = d.title || d.maker || kind || "Unnamed device";
  // one that answers on no port has nothing to reach
  const reached = d.ports.length > 0;
  const meta = [kind === title ? "" : kind, d.address, reached ? "" : "Nothing to connect to", d.waiting ? "Waiting for the box" : ""].filter(Boolean).join(" · ");
  const row = el("c-row", { icon: icons[d.kind] ?? "home", title, meta });
  if (reached) {
    const toggle = el("c-toggle", { label: title, checked: on });
    toggle.addEventListener("change", async (e) => {
      // one switched off stays in view, to be switched on again
      const had = looked.get(box.key)?.found ?? [];
      if (!had.some((f) => f.mac === d.mac)) looked.set(box.key, { ...looked.get(box.key), found: [...had, { mac: d.mac, title: d.title, kind: d.kind, ports: d.ports, address: "" }] });
      try { await ask({ do: "homeSwitch", box: box.key, device: d, on: e.detail }); redraw(); }
      catch (err) { toggle.checked = !e.detail; fail(err); }
    });
    row.end = toggle;
  }
  return row;
}

function home(box, several, redraw) {
  const seen = looked.get(box.key);
  const on = new Set(box.on.map((d) => d.mac));
  const rows = [
    ...box.on.map((d) => deviceRow(box, { ...seen?.found?.find((f) => f.mac === d.mac), ...d }, true, redraw)),
    ...(seen?.found ?? []).filter((d) => !on.has(d.mac)).map((d) => deviceRow(box, d, false, redraw)),
  ];
  const scan = el("c-button", { label: seen?.looking ? "Scanning…" : "Scan", busy: Boolean(seen?.looking), disabled: Boolean(seen?.looking), variant: "secondary", size: "small", onclick: async () => {
    const last = looked.get(box.key)?.found;
    looked.set(box.key, { looking: true, found: last });
    redraw();
    try { looked.set(box.key, { found: (await ask({ do: "homeScan", box: box.key })).found }); }
    catch (e) { looked.set(box.key, { found: last, failed: e }); }
    redraw();
  } });
  const none = seen?.found ? "Nothing found" : seen?.looking ? "Scanning…" : "None switched on";
  return el("section", { className: "sect", dataset: { homeBox: box.key } },
    el("div", { className: "sect-head" }, el("h2", { text: several ? `Devices at home · ${box.name}` : "Devices at home" }), el("div", { className: "buttons" }, scan)),
    seen?.failed ? says(el("div", { className: "empty" }), seen.failed) : null,
    rows.length ? el("div", { className: "card rows" }, ...rows) : seen?.failed ? null : el("div", { className: "empty", text: none }));
}

// Nothing is shown while no box of the account can look at its home
export function homeDevices() {
  const body = el("div", { className: "home-devices" });
  let shown = "", again = 0;
  const draw = async () => {
    clearTimeout(again);
    let s;
    try { s = await ask({ do: "home" }); }
    catch { return; }
    const boxes = s?.boxes ?? [];
    const now = JSON.stringify([boxes, [...looked].map(([k, v]) => [k, v.looking, v.found, String(v.failed ?? "")])]);
    // drawn again only when something changed: a switch keeps its focus
    if (now !== shown) { shown = now; body.replaceChildren(...boxes.map((b) => home(b, boxes.length > 1, draw))); }
    if (s?.asking || boxes.some((b) => b.waiting)) again = setTimeout(() => { if (body.isConnected) draw(); }, 1500);
  };
  draw();
  return body;
}

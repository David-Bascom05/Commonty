// Settings, Network (docs/design/compute.md, Networking): the private
// networks this device is on, ports from this computer carried to names on
// them, and joining through the system once the person allows it
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, toast } from "../../app.js";
import { internetHome } from "./internet-home.js";

const ask = (action) => invoke("network", { action });

function section(title, body, ...buttons) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body, ...buttons);
}

const kindWord = (k) => ({ member: "Yours", org: "Organisation", game: "Game server" })[k] ?? k;

function networkCard(n, s) {
  const joined = n.joined?.system ? `Through the system (${n.joined.system})` : n.joined === "app" ? "In the app" : "Joining";
  return el("div", { className: "card rows" },
    el("c-row", { icon: "team", title: `${n.label} · ${kindWord(n.kind)}`, meta: `${n.me}.internal · ${n.v6}${n.v4 ? ` · ${n.v4}` : ""}`, end: el("span", { className: "meta", text: joined }) }),
    // a phone has one VPN, which the person's own network has while it stays on
    s.appOnly && !n.stays ? el("p", { className: "meta", text: "On this phone it works inside Commonty only, while your private network stays on." }) : "",
    ...n.nodes.map((x) => el("c-row", { icon: x.hosted ? "box" : "laptop", title: x.name })));
}

function forwardForm(done) {
  const name = el("c-field", { id: "fwd-name", label: "Name", placeholder: "db.blog.internal", mono: true });
  const port = el("c-field", { id: "fwd-port", label: "Port", placeholder: "5432", mono: true });
  const add = el("c-button", { label: "Forward", type: "submit", variant: "secondary", size: "small" });
  return el("form", { className: "card fwd", onsubmit: async (e) => {
    e.preventDefault();
    try {
      const r = await ask({ do: "forward", name: name.value.trim(), port: Number(port.value) });
      toast(`localhost:${r.local} → ${name.value.trim()}:${port.value}`);
      done();
    } catch (err) { fail(err); }
  } }, name, port, add);
}

function systemRow(s, done, title = "Join through the system") {
  const row = el("c-row", { icon: "lock", title, meta: s.system ? "On: every program on this device reaches the networks" : "Off: only the app and its forwards" });
  if (!s.systemOffered) {
    row.update({ meta: "This device joins in the app" });
    return row;
  }
  if (s.system) {
    if (s.systemAnothers) row.update({ meta: "Another person on this computer uses this. Your networks are in the app" });
    row.update({ action: "Turn off" });
    row.onaction = async () => { try { await ask({ do: "system", on: false }); done(); } catch (e) { fail(e); } };
    return row;
  }
  row.update({ action: "Turn on" });
  row.onaction = () => {
    // the person allows it here first; the system then asks in its own words
    const prompt = el("div", { className: "card" },
      el("c-notice", { tone: "warn", text: "Every program on this device will reach your networks' computers, sites and servers by name. The system asks you to allow it next." }),
      el("div", { className: "buttons" },
        el("c-button", { label: "Allow", onclick: async () => { try { await ask({ do: "system", on: true }); done(); } catch (e) { fail(e); } } }),
        el("c-button", { label: "Not now", variant: "secondary", onclick: () => prompt.replaceWith(row) })));
    row.replaceWith(prompt);
  };
  return row;
}

// The switch alone, for a guest: they have Games and no Settings, and a game
// reaches a server only over the network
export function networkSwitch(title) {
  const body = el("section", { className: "network-tab" });
  const draw = () => ask({ do: "status" }).then((s) => {
    body.replaceChildren(el("div", { className: "card rows" }, systemRow(s, draw, title)));
  }).catch(fail);
  draw();
  return body;
}

export function networkTab() {
  const body = el("c-sections", { className: "tab network-tab" }, el("div", { className: "empty", text: "Loading…" }));
  // drawn by itself: a forward added does not begin it anew
  const home = internetHome();
  const draw = () => ask({ do: "status" }).then((s) => {
    const nets = s.networks.length ? s.networks.map((n) => networkCard(n, s)) : [el("div", { className: "empty", text: "No networks yet" })];
    const fwds = el("div", { className: "card rows" }, ...s.forwards.map((f) => {
      const state = f.state?.down ? `Down: ${f.state.down}` : f.state === "up" ? "" : " · Waiting for the name";
      const r = el("c-row", { icon: f.state?.down ? "warn" : "globe", title: `localhost:${f.local}`, meta: `${f.name}:${f.port}${f.state?.down ? ` · ${state}` : state}`, action: "Remove", danger: true, confirm: "Stop this forward?" });
      r.onaction = async () => { try { await ask({ do: "unforward", local: f.local }); draw(); } catch (e) { fail(e); } };
      return r;
    }));
    body.replaceChildren(
      section("Networks", el("div", { className: "nets" }, ...nets)),
      section("Forwards", s.forwards.length ? fwds : el("div", { className: "empty", text: "None" }), forwardForm(draw)),
      section("This device", el("div", { className: "card rows" }, systemRow(s, draw))),
      home);
  }).catch((e) => { body.replaceChildren(el("div", { className: "empty", text: "Networks could not be read" })); fail(e); });
  draw();
  return body;
}

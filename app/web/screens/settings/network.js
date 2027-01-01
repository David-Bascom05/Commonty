// Settings, Network (docs/design/compute.md, Networking): the private
// networks this device is on with the computers there, ports of this computer
// carried to names on them, and every program using them once the person
// allows it
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import { invoke, fail, go, status, toast } from "../../app.js";
import { internetHome } from "./internet-home.js";

const ask = (action) => invoke("network", { action });

const kind = { org: "Organisation", game: "Game server" };

// a section with its heading: what it is and how it stands beside the name, a button at the end
function section(title, badges, body, button) {
  const name = el("h2", { text: title }), said = badges.filter(Boolean);
  const head = said.length ? el("div", { className: "sect-head net-name" }, name, ...said) : name;
  return el("section", { className: "sect" }, button ? el("div", { className: "sect-head" }, head, el("div", { className: "buttons" }, button)) : head, body);
}

function address([label, value]) {
  const words = el("code", { text: value });
  return el("div", { className: "address" }, el("span", { text: label }), words, el("c-iconbutton", { icon: "copy", label: `Copy ${value}`, size: "small", onclick: async () => {
    try { await navigator.clipboard.writeText(value); toast("Copied"); } catch { getSelection().selectAllChildren(words); }
  } }));
}

// one computer by its short name, the whole one under it, its addresses behind
// a press: the whole name is then the first of them, and not said twice
function computer({ name, v6, v4, hosted }, { also, system, ...more }) {
  let shown = null;
  const says = () => [shown ? null : name, also].filter(Boolean).join("\n");
  const row = el("c-row", { icon: hosted ? "box" : "laptop", title: name.split(".")[0], meta: says(), action: "Addresses", ...more });
  row.onaction = () => {
    if (shown) { shown.remove(); shown = null; row.update({ meta: says() }); return; }
    shown = el("div", { className: "at" }, ...[["Name", name], ["IPv4", v4], ["IPv6", v6], ["Interface", system]].filter(([, value]) => value).map(address));
    row.after(shown);
    row.update({ meta: says() });
  };
  return row;
}

function network(n, s) {
  const me = `${n.me}.internal`;
  return section(n.kind === "member" ? "Your network" : n.label,
    // connected is as it should be, and not said
    [kind[n.kind] && el("span", { className: "net-kind", text: kind[n.kind] }), n.joined ? null : el("c-badge", { text: "Connecting", tone: "amber" })],
    el("div", { className: "card rows" },
      computer({ name: me, v6: n.v6, v4: n.v4 }, { badge: "This device", also: n.joined?.system && "Used by every program", system: n.joined?.system }),
      // a phone has one VPN, which the person's own network has while it stays on
      s.appOnly && !n.stays ? el("p", { className: "meta", text: "On this phone it works inside Commonty only, while your private network stays on." }) : "",
      // a link is made when something is sent: without one a computer is not down
      ...n.nodes.map((x) => computer(x, x.connected ? { badge: "Connected" } : { badge: "Idle", badgeTone: "grey" }))));
}

function newForward(done) {
  const name = el("c-field", { label: "Name", placeholder: "db.blog.internal", mono: true, required: true });
  const port = el("c-field", { label: "Port", placeholder: "5432", mono: true, required: true });
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const add = el("c-button", { label: "Add", onclick: () => form.requestSubmit() });
  const form = el("form", { className: "forward-form", noValidate: true }, name, port, problem);
  form.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); form.requestSubmit(); } });
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (add.busy) return;
    problem.hidden = true;
    const to = name.value.trim(), n = Number(port.value);
    name.error = to ? null : "Type a name";
    port.error = Number.isInteger(n) && n > 0 && n < 65536 ? null : "1 to 65535";
    if (name.error || port.error) { (name.error ? name : port).focus(); return; }
    add.busy = true;
    try {
      await ask({ do: "forward", name: to, port: n });
      p.close();
      done();
    } catch (err) { problem.failure = err; problem.hidden = false; }
    finally { add.busy = false; }
  });
  const p = popup({ title: "Forward a port", className: "small", body: form, foot: add });
}

function forwards(all, done) {
  const rows = all.map((f) => {
    const down = f.state?.down;
    const r = el("c-row", { icon: down ? "warn" : "globe", title: `localhost:${f.local}`, meta: `${f.name}:${f.port}${down ? `\n${down}` : ""}`,
      ...(down ? { badge: "Down", badgeTone: "amber" } : f.state === "up" ? {} : { badge: "Waiting for the name", badgeTone: "grey" }),
      action: "Remove", danger: true, confirm: "Stop this forward?" });
    r.onaction = async () => { try { await ask({ do: "unforward", local: f.local }); done(); } catch (e) { fail(e); } };
    return r;
  });
  return section("Forwarded ports", [], el("div", { className: "card rows" }, ...(rows.length ? rows : [el("c-empty", { quiet: true, title: "No port is forwarded" })])),
    el("c-button", { label: "Forward a port", variant: "secondary", size: "small", onclick: () => newForward(done) }));
}

function systemRow(s, done, title = "Use your networks in every program") {
  if (!s.systemOffered) return el("c-row", { icon: "globe", title, meta: "This device can only use them in Commonty" });
  const toggle = el("c-toggle", { label: title, checked: s.system });
  const set = (on) => ask({ do: "system", on });
  toggle.addEventListener("change", async () => {
    if (!toggle.checked) {
      try { await set(false); } catch (e) { fail(e); }
      done();
      return;
    }
    // the person allows it here first; the system then asks in its own words
    confirmPopup({ title: `${title}?`, yes: "Allow", danger: false, onclose: done,
      text: "Every program on this device will reach your networks' computers, sites and servers by name. The system asks you to allow it next.",
      onyes: async () => { try { await set(true); } catch (e) { fail(e); throw e; } } });
  });
  return el("c-row", { icon: "globe", title, meta: s.system && s.systemAnothers ? "Another person on this computer uses this. Your networks are in the app" : undefined, end: toggle });
}

// The switch alone, for a guest: they have Games and no Settings, and a game
// reaches a server only over the network
export function networkSwitch(title) {
  const body = el("section", { className: "network-tab" });
  const draw = () => ask({ do: "status" }).then((s) => { body.replaceChildren(el("div", { className: "card rows" }, systemRow(s, draw, title))); }).catch(fail);
  draw();
  return body;
}

export function networkTab() {
  const body = el("c-sections", { className: "tab network-tab" }, el("div", { className: "empty", text: "Loading…" }));
  // drawn by itself: a forward added does not begin it anew
  const home = internetHome();
  const draw = () => ask({ do: "status" }).then((s) => {
    // a computer of one's own is what a member's network is made with
    const none = () => el("section", { className: "sect wide" }, el("c-empty", { icon: "globe", title: "No networks yet",
      action: status.apps?.includes("computers") ? el("c-button", { label: "Make a computer", onclick: () => go("computers") }) : undefined }));
    body.replaceChildren(...[
      ...(s.networks.length ? s.networks.map((n) => network(n, s)) : [none()]),
      s.networks.length || s.forwards.length ? forwards(s.forwards, draw) : null,
      section("This device", [], el("div", { className: "card rows" }, systemRow(s, draw))),
      home].filter(Boolean));
  }).catch((e) => { body.replaceChildren(el("section", { className: "sect wide" }, el("c-empty", { failure: e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: draw }) }))); });
  draw();
  return body;
}

// Settings, AI (docs/design/ai.md): where AI runs, each service's routes,
// provider keys, and apps on this computer. The account's choices, kept in
// its own storage, the same on every device. A key is pasted once and
// never shown again: only its last four characters come back
"use strict";

import { el } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { invoke, fail, toast, when, go } from "../../app.js";

const ask = (action) => invoke("ai", { action });

const WHERE = [
  ["anywhere", "Anywhere in Commonty"],
  ["myAndFamily", "My and family boxes"],
  ["devicesOnly", "My devices only"],
];
const SERVICE = { files: "Files", mail: "Mail", photos: "Photos", calendar: "Calendar", contacts: "Contacts", git: "Git", movies: "Movies" };
const ROUTES = [["devices", "My devices"], ["boxes", "My boxes"], ["community", "Community boxes"], ["providers", "Provider keys"]];

let known = null;

function section(title, body) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body);
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}

function check(label, on, disabled, change) {
  const c = el("input", { type: "checkbox", checked: on, disabled, ariaLabel: label, onchange: () => change(c.checked) });
  return el("label", { className: "ai-route" }, c, el("span", { text: label }));
}

function addKey(redraw) {
  const providers = known?.providers ?? [];
  const sel = el("select", { className: "ai-field", ariaLabel: "Provider" }, ...providers.map((p) => el("option", { value: p.id, text: p.name })));
  const secret = el("input", { type: "password", className: "ai-field", placeholder: "Key", autocomplete: "off", spellcheck: false, ariaLabel: "Key" });
  const base = el("input", { type: "url", className: "ai-field", placeholder: "https://…/v1", ariaLabel: "Address", hidden: true });
  sel.onchange = () => { base.hidden = !providers.find((p) => p.id === sel.value)?.custom; };
  const save = el("button", { type: "button", className: "c-btn primary", text: "Add key" });
  const p = popup({ title: "Add a provider key", body: el("div", { className: "ai-form" }, sel, base, secret),
    foot: [el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() }), save] });
  save.onclick = async () => {
    save.disabled = true;
    try {
      await ask({ do: "addKey", provider: sel.value, secret: secret.value, base: base.hidden ? null : base.value });
      secret.value = "";
      p.close();
      toast("Key added");
      redraw();
    } catch (e) { fail(e); save.disabled = false; }
  };
  secret.focus();
}

function addApp(redraw) {
  const keys = known?.keys ?? [];
  const name = el("input", { className: "ai-field", placeholder: "App name", ariaLabel: "App name" });
  const key = el("select", { className: "ai-field", ariaLabel: "Provider key" }, ...keys.map((k) => el("option", { value: k.id, text: k.name })));
  const make = el("button", { type: "button", className: "c-btn primary", text: "Make key" });
  const p = popup({ title: "Add an app", body: el("div", { className: "ai-form" }, name, key),
    foot: [el("button", { type: "button", className: "c-btn quiet", text: "Cancel", onclick: () => p.close() }), make] });
  make.onclick = async () => {
    make.disabled = true;
    try {
      const r = await ask({ do: "addApp", name: name.value, limit: key.value ? { provider: key.value } : {} });
      p.close();
      const shown = popup({ title: `Key for ${r.app.name}`, className: "small",
        body: el("div", { className: "ai-form" }, el("c-codebox", { text: r.key }),
          known?.endpoint?.port ? el("p", { className: "c-popup-text mono", text: `http://127.0.0.1:${known.endpoint.port}/v1` }) : null),
        foot: [el("button", { type: "button", className: "c-btn primary", text: "Done", onclick: () => shown.close() })] });
      redraw();
    } catch (e) { fail(e); make.disabled = false; }
  };
  name.focus();
}

export function aiTab() {
  const body = el("div", { className: "tab ai-tab" }, el("div", { className: "empty", text: known ? "" : "Loading…" }));
  const draw = (s) => {
    known = s;
    const where = el("select", { className: "lock-after", ariaLabel: "Where AI runs" }, ...WHERE.map(([v, t]) => el("option", { value: v, text: t })));
    where.value = s.settings.where ?? "anywhere";
    where.onchange = () => ask({ do: "set", where: where.value }).then((r) => { known.settings = r.settings; }).catch(fail);
    const keys = s.keys.map((k) => el("c-row", { icon: "key", title: k.name, meta: `${k.providerName} · …${k.last4}`,
      end: el("button", { type: "button", className: "act", text: "Remove", onclick: () => confirmPopup({ title: `Remove ${k.name}?`, text: "Chats pinned to it stop until another key is picked.", yes: "Remove",
        onyes: () => ask({ do: "removeKey", id: k.id }).then(reload) }) }) }));
    const apps = s.apps.map((a) => el("c-row", { icon: "code", title: a.name, meta: a.lastUsed ? `Used ${when(a.lastUsed)}${a.lastProgram ? ` by ${a.lastProgram}` : ""}` : "Not used yet",
      end: el("button", { type: "button", className: "act", text: "Revoke", onclick: () => confirmPopup({ title: `Revoke ${a.name}?`, text: "Its key stops working on every device.", yes: "Revoke",
        onyes: () => ask({ do: "revokeApp", id: a.id }).then(reload) }) }) }));
    body.replaceChildren(
      el("button", { type: "button", className: "c-btn quiet ai-back", text: "Back to AI", onclick: () => go("ai", {}) }),
      section("Where AI runs", el("div", { className: "card rows" }, el("c-row", { icon: "spark", title: "Models run", end: where }))),
      section("Provider keys", el("div", { className: "card rows" }, ...keys,
        el("c-row", { icon: "plus", title: "Add a key", end: el("button", { type: "button", className: "act", text: "Add", onclick: () => addKey(reload) }) }))),
      section("Apps on this computer", el("div", { className: "card rows" },
        el("c-row", { icon: "laptop", title: "Let apps on this computer use AI", meta: s.endpoint.port ? `http://127.0.0.1:${s.endpoint.port}/v1` : "",
          end: s.endpoint.offered ? toggle("Let apps on this computer use AI", Boolean(s.endpoint.port), (on) => ask({ do: "endpoint", on }).then(reload).catch(fail)) : el("span", { className: "meta", text: "Linux first" }) }),
        ...apps,
        el("c-row", { icon: "plus", title: "Add an app", end: el("button", { type: "button", className: "act", text: "Add", disabled: !s.keys.length, onclick: () => addApp(reload) }) }))));
  };
  const reload = () => ask({ do: "state" }).then(draw).catch(fail);
  if (known) draw(known);
  reload();
  return body;
}


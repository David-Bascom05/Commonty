// AI turned on, and its settings (docs/design/ai.md): the models on this
// device, provider keys, and programs on this computer. The account's
// choices, the same on every device; the models and the address for
// programs are this device's. A key is pasted once and never shown again:
// only its last four characters come back
"use strict";

import { el } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { fail, size, toast, when } from "../../app.js";
import { ai, ask, loadChats, loadState, localModels } from "./state.js";

const reload = () => loadState().then(() => ai.draw?.()).catch(fail);
const act = (p) => p.then(reload).catch(fail);
const setOn = (on) => ask({ do: "set", on }).then((r) => { ai.state.settings = r.settings; });

function section(title, ...rows) {
  return el("section", { className: "sect" }, el("h2", { text: title }), el("div", { className: "card rows" }, ...rows));
}

const act2 = (text, onclick, props = {}) => el("button", { type: "button", className: "act", text, onclick, ...props });

// how it runs here, in the words a person choosing needs
function runs(m) {
  const { gpu, suits, looked } = ai.state.local;
  if (!looked) return "";
  if (gpu && (m.id === suits || m.size < (localModels().find((x) => x.id === suits)?.size ?? 0))) return `Runs on ${gpu}`;
  return m.id === suits ? "Runs on the processor" : "Slow on this computer";
}

function modelRow(m) {
  const getting = ai.state.local.getting === m.id;
  const bar = el("progress", { className: "ai-progress", max: m.size, value: m.got, ariaLabel: `${m.name} downloaded` });
  const row = el("c-row", { icon: "spark", title: m.name });
  const facts = () => [m.got && !m.ready ? `${size(m.got)} of ${size(m.size)}` : size(m.size), m.licence, m.ready || getting ? "" : runs(m)].filter(Boolean).join(" · ");
  row.update({ meta: facts(), ...(m.id === ai.state.local.suits ? { badge: "Suits this computer" } : {}),
    end: m.ready ? act2("Remove", () => confirmPopup({ title: `Remove ${m.name}?`, text: `${size(m.size)} on this device is freed.`, yes: "Remove", onyes: () => ask({ do: "removeModel", model: m.id }).then(reload) }))
      : getting ? act2("Pause", () => ask({ do: "pause" }).catch(fail))
      : act2(m.got ? "Resume" : "Download", () => act(ask({ do: "get", model: m.id })), { disabled: Boolean(ai.state.local.getting) }) });
  const item = el("div", { className: "ai-model" }, row, getting || (m.got && !m.ready) ? bar : null);
  item.progress = () => { bar.value = m.got; const t = row.querySelector(".meta"); if (t) t.textContent = facts(); };
  return item;
}

// Turning AI on, and until there is something to answer: a model for this
// device, or a key
export function start() {
  const { local, settings } = ai.state;
  const some = localModels().find((m) => m.id === local.getting || m.got);
  if (settings.on && some) {
    const row = modelRow(some);
    const box = el("div", { className: "ai-start" }, el("h1", { className: "ai-title", text: local.getting ? "Downloading" : "Download paused" }), el("div", { className: "card rows" }, row),
      el("c-button", { label: "Add a provider key", variant: "quiet", onclick: () => addKey() }));
    box.progress = row.progress;
    return box;
  }
  const options = [
    ...localModels().map((m) => ({ value: m.id, label: m.name, line: [m.ready ? "Downloaded" : `${size(m.size)} download`, runs(m)].filter(Boolean).join(" · "), ...(m.id === local.suits ? { tag: "Suits this computer", tone: "green" } : {}) })),
    { value: "key", label: "A provider key", line: "Your chats go to that provider" },
  ];
  const choice = el("c-choice", { options, value: local.suits ?? (local.looked ? "key" : ""), cols: 1 });
  choice.ariaLabel = "What answers";
  const go = el("c-button", { label: "Turn on AI", full: true, onclick: async () => {
    const what = choice.querySelector("input:checked")?.value;
    if (!what) return;
    go.disabled = true;
    try {
      await setOn(true);
      if (what === "key") addKey();
      else if (!localModels().find((m) => m.id === what)?.ready) await ask({ do: "get", model: what });
      await reload();
    } catch (e) { fail(e); } finally { go.disabled = false; }
  } });
  return el("div", { className: "ai-start" }, el("h1", { className: "ai-title", text: "What should answer?" }), choice, go);
}

const cancel = (close) => el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: close });

export function addKey() {
  const providers = ai.state?.providers ?? [];
  const sel = el("select", { className: "ai-field", ariaLabel: "Provider" }, ...providers.map((p) => el("option", { value: p.id, text: p.name })));
  const secret = el("c-field", { label: "Key", type: "password" });
  const base = el("c-field", { label: "Address", type: "url", placeholder: "https://…/v1", hidden: true });
  sel.onchange = () => { base.hidden = !providers.find((p) => p.id === sel.value)?.custom; };
  const save = el("c-button", { label: "Add key", size: "small", onclick: async () => {
    save.disabled = true;
    try {
      await ask({ do: "addKey", provider: sel.value, secret: secret.value, base: base.hidden ? null : base.value });
      secret.value = "";
      p.close();
      toast("Key added");
      await reload();
    } catch (e) { fail(e); save.disabled = false; }
  } });
  const p = popup({ title: "Add a provider key", body: el("div", { className: "ai-form" }, sel, base, secret), foot: [cancel(() => p.close()), save] });
  secret.focus();
}

function addProgram() {
  const own = localModels().find((m) => m.ready);
  const name = el("c-field", { label: "Name" });
  const from = el("select", { className: "ai-field", ariaLabel: "Answers come from" },
    ...(own ? [el("option", { value: "", text: `${own.name} · this device` })] : []),
    ...ai.state.keys.map((k) => el("option", { value: k.id, text: k.name })));
  const make = el("c-button", { label: "Make key", size: "small", onclick: async () => {
    make.disabled = true;
    try {
      const r = await ask({ do: "addApp", name: name.value, limit: from.value ? { provider: from.value } : {} });
      p.close();
      const port = ai.state.endpoint.port;
      const shown = popup({ title: `Key for ${r.app.name}`, className: "small",
        body: el("div", { className: "ai-form" }, el("c-codebox", { value: r.key }), port ? el("c-codebox", { value: `http://127.0.0.1:${port}/v1` }) : null,
          el("p", { className: "c-popup-text", text: "The key is shown once." })),
        foot: [el("c-button", { label: "Done", size: "small", onclick: () => shown.close() })] });
      await reload();
    } catch (e) { fail(e); make.disabled = false; }
  } });
  const p = popup({ title: "Add a program", body: el("div", { className: "ai-form" }, name, from), foot: [cancel(() => p.close()), make] });
  name.focus();
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}

function sections() {
  const s = ai.state;
  const ask1 = (title, text, yes, onyes) => confirmPopup({ title, text, yes, onyes: () => onyes().then(reload) });
  const keys = s.keys.map((k) => el("c-row", { icon: "key", title: k.name, meta: `${k.providerName} · …${k.last4}`,
    end: act2("Remove", () => ask1(`Remove ${k.name}?`, "Chats that use it wait until another model is picked.", "Remove", () => ask({ do: "removeKey", id: k.id }))) }));
  const programs = s.apps.map((a) => el("c-row", { icon: "code", title: a.name, meta: a.lastUsed ? `Used ${when(a.lastUsed)}` : "Not used yet",
    end: act2("Revoke", () => ask1(`Revoke ${a.name}?`, "Its key stops working on every device.", "Revoke", () => ask({ do: "revokeApp", id: a.id }))) }));
  return [
    section("AI", el("c-row", { icon: "power", title: "Use AI", end: toggle("Use AI", s.settings.on, (on) => act(setOn(on))) })),
    s.local.offered ? section("Models on this device", ...localModels().map(modelRow)) : null,
    section("Provider keys", ...keys, el("c-row", { icon: "plus", title: "Add a key", end: act2("Add", addKey) })),
    s.endpoint.offered ? section("Programs on this computer",
      el("c-row", { icon: "laptop", title: "Let programs use AI", meta: s.endpoint.port ? `http://127.0.0.1:${s.endpoint.port}/v1` : "Off",
        end: toggle("Let programs use AI", Boolean(s.endpoint.port), (on) => act(ask({ do: "endpoint", on }))) }),
      ...programs,
      el("c-row", { icon: "plus", title: "Add a program", end: act2("Add", addProgram, { disabled: !s.keys.length && !localModels().some((m) => m.ready) }) })) : null,
  ].filter(Boolean);
}

export const aiSettings = (sidebar) => ({
  frame: "app",
  service: "AI",
  search: false,
  render() {
    const page = el("div", { className: "ai-page" });
    let rows = [];
    const redraw = (what) => {
      if (!ai.state || what === "words") return;
      if (what === "download") { for (const r of rows) r.progress(); return; }
      const all = sections();
      const at = page.querySelector(".ai-scroll")?.scrollTop ?? 0;
      page.replaceChildren(sidebar("settings", null), el("main", { className: "ai-main" }, el("div", { className: "ai-scroll" }, el("div", { className: "ai-column" }, ...all))));
      page.querySelector(".ai-scroll").scrollTop = at;
      rows = [...page.querySelectorAll(".ai-model")];
    };
    ai.draw = redraw;
    redraw();
    Promise.all([loadState(), ai.chats ? null : loadChats()]).then(() => { if (ai.draw === redraw) redraw(); }).catch(fail);
    return page;
  },
  changed() { reload(); },
  leave() { ai.draw = null; },
});

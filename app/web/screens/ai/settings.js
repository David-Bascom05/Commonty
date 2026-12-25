// AI turned on, and its settings (docs/design/ai.md): the models on the
// person's boxes and this device, provider keys, and programs on this computer. The account's
// choices, the same on every device; the models and the address for
// programs are this device's. A key is pasted once and never shown again:
// only its last four characters come back
"use strict";

import { el } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { fail, size, toast, when } from "../../app.js";
import { ai, ask, loadChats, loadState, boxes, localModels } from "./state.js";

const reload = () => loadState().then(() => ai.draw?.()).catch(fail);
const act = (p) => p.then(reload).catch(fail);
const setOn = (on) => ask({ do: "set", on }).then((r) => { ai.state.settings = r.settings; });

function section(title, ...rows) {
  return el("section", { className: "sect" }, el("h2", { text: title }), el("div", { className: "card rows" }, ...rows));
}

// a row of the kit's, and what its button does
function rowOf({ onaction, ...is }) {
  const row = el("c-row", is);
  row.onaction = onaction;
  return row;
}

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
  const [action, does] = m.ready ? ["Remove", () => confirmPopup({ title: `Remove ${m.name}?`, text: `${size(m.size)} on this device is freed.`, yes: "Remove", onyes: () => ask({ do: "removeModel", model: m.id }).then(reload) })]
      : getting ? ["Pause", () => ask({ do: "pause" }).catch(fail)]
      : ai.state.local.getting ? [] // one at a time
      : [m.got ? "Resume" : "Download", () => act(ask({ do: "get", model: m.id }))];
  row.onaction = does;
  row.update({ action, meta: facts(), ...(m.id === ai.state.local.suits ? { badge: "Suits this computer" } : {}) });
  const item = el("div", { className: "ai-model" }, row, getting || (m.got && !m.ready) ? bar : null);
  item.progress = () => { bar.value = m.got; const t = row.querySelector(".meta"); if (t) t.textContent = facts(); };
  return item;
}

// AI on a box: the switch, and its model while it is on
function boxRows(b) {
  return [el("c-row", { icon: "box", title: b.name, meta: "Reads a chat while it answers",
    end: toggle(`AI on ${b.name}`, b.on, (on) => act(ask({ do: on ? "boxOn" : "boxOff", box: b.id }))) }), b.on ? boxRow(b) : null];
}

// a box's model; what it got is read again while it downloads (boxes.rs)
function boxRow(b) {
  const m = b.model;
  const to = (what) => act(ask({ do: what, box: b.id }));
  const [action, onaction] = m.ready ? ["Remove", () => confirmPopup({ title: `Remove ${m.name}?`, text: `${size(m.size)} on ${b.name} is freed.`, yes: "Remove", onyes: () => ask({ do: "boxRemove", box: b.id }).then(reload) })]
    : b.getting ? ["Pause", () => to("boxStop")]
    : [m.got ? "Resume" : "Download", () => to("boxGet")];
  const row = rowOf({ icon: "spark", title: m.name, action, onaction,
    meta: [b.name, m.got && !m.ready ? `${size(m.got)} of ${size(m.size)}` : size(m.size), m.licence].join(" · ") });
  const item = el("div", { className: "ai-model" }, row,
    b.getting || (m.got && !m.ready) ? el("progress", { className: "ai-progress", max: m.size, value: m.got, ariaLabel: `${m.name} downloaded` }) : null,
    b.error ? el("c-notice", { tone: "warn", text: b.error }) : null);
  item.progress = () => {};
  return item;
}

// Turning AI on, and until there is something to answer: a model for this
// device, or a key
export function start() {
  const { local, settings } = ai.state;
  const some = localModels().find((m) => m.id === local.getting || m.got);
  const onBox = boxes().find((b) => b.getting || (b.model?.got && !b.model.ready));
  if (settings.on && (some || onBox)) {
    const row = some ? modelRow(some) : boxRow(onBox);
    const box = el("div", { className: "ai-start" }, el("h1", { className: "ai-title", text: (some ? local.getting : onBox.getting) ? "Downloading" : "Download paused" }), el("div", { className: "card rows" }, row),
      el("c-button", { label: "Add a provider key", variant: "quiet", onclick: () => addKey() }));
    box.progress = row.progress;
    return box;
  }
  const options = [
    ...boxes().map((b) => ({ value: `box ${b.id}`, label: b.model?.name ?? b.name, line: `${b.model ? `On ${b.name}, which reads` : "Reads"} a chat while it answers${b.model ? ` · ${b.model.ready ? "Downloaded" : `${size(b.model.size)} download`}` : ""}`, tag: "Your box", tone: "green" })),
    ...localModels().map((m) => ({ value: m.id, label: m.name, line: [m.ready ? "Downloaded" : `${size(m.size)} download`, runs(m)].filter(Boolean).join(" · "), ...(m.id === local.suits ? { tag: "Suits this computer", tone: "green" } : {}) })),
    { value: "key", label: "A provider key", line: "Your chats go to that provider" },
  ];
  const choice = el("c-choice", { options, value: options[0].value.startsWith("box ") ? options[0].value : local.suits ?? (local.looked ? "key" : ""), cols: 1 });
  choice.ariaLabel = "What answers";
  const go = el("c-button", { label: "Turn on AI", full: true, onclick: async () => {
    const what = choice.querySelector("input:checked")?.value;
    if (!what) return;
    go.disabled = true;
    try {
      await setOn(true);
      if (what === "key") addKey();
      else if (what.startsWith("box ")) { const b = boxes().find((x) => x.id === what.slice(4)); if (b && !b.on) await ask({ do: "boxOn", box: b.id }); if (b && !b.model?.ready) await ask({ do: "boxGet", box: b.id }); }
      else if (!localModels().find((m) => m.id === what)?.ready) await ask({ do: "get", model: what });
      await reload();
    } catch (e) { fail(e); } finally { go.disabled = false; }
  } });
  return el("div", { className: "ai-start" }, el("h1", { className: "ai-title", text: "What should answer?" }), choice, go);
}

const cancel = (close) => el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: close });

export function addKey() {
  const providers = ai.state?.providers ?? [];
  const sel = el("c-select", { label: "Provider", value: providers[0]?.id, options: providers.map((p) => ({ value: p.id, label: p.name })) });
  const secret = el("c-field", { label: "Key", type: "password" });
  const base = el("c-field", { label: "Address", type: "url", placeholder: "https://…/v1", hidden: true });
  sel.onchange = () => { base.hidden = !providers.find((p) => p.id === sel.value)?.custom; };
  const save = el("c-button", { label: "Add key", size: "small", onclick: async () => {
    save.disabled = true;
    // the page holds the key no longer than this, added or not
    const typed = secret.value;
    secret.value = "";
    try {
      await ask({ do: "addKey", provider: sel.value, secret: typed, base: base.hidden ? null : base.value });
      p.close();
      toast("Key added");
      await reload();
    } catch (e) { fail(e); save.disabled = false; }
  } });
  const p = popup({ title: "Add a provider key", body: el("div", { className: "ai-form" }, sel, base, secret), foot: [cancel(() => p.close()), save], onclose: () => { secret.value = ""; } });
  secret.focus();
}

function addProgram() {
  const own = localModels().find((m) => m.ready);
  const name = el("c-field", { label: "Name" });
  const from = el("c-select", { label: "Answers come from", value: own ? "" : ai.state.keys[0]?.id,
    options: [...(own ? [{ value: "", label: `${own.name} · this device` }] : []), ...ai.state.keys.map((k) => ({ value: k.id, label: k.name }))] });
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
  const keys = s.keys.map((k) => rowOf({ icon: "key", title: k.name, meta: `${k.providerName} · …${k.last4}`,
    action: "Remove", onaction: () => ask1(`Remove ${k.name}?`, "Chats that use it wait until another model is picked.", "Remove", () => ask({ do: "removeKey", id: k.id })) }));
  const programs = s.apps.map((a) => rowOf({ icon: "code", title: a.name, meta: a.lastUsed ? `Used ${when(a.lastUsed)}` : "Not used yet",
    action: "Revoke", onaction: () => ask1(`Revoke ${a.name}?`, "Its key stops working on every device.", "Revoke", () => ask({ do: "revokeApp", id: a.id })) }));
  return [
    section("AI", el("c-row", { icon: "power", title: "Use AI", end: toggle("Use AI", s.settings.on, (on) => act(setOn(on))) })),
    boxes().length ? section("Models on your boxes", ...boxes().flatMap(boxRows).filter(Boolean)) : null,
    s.local.offered ? section("Models on this device", ...localModels().map(modelRow)) : null,
    section("Provider keys", ...keys, rowOf({ icon: "plus", title: "Add a key", action: "Add", onaction: addKey })),
    s.endpoint.offered ? section("Programs on this computer",
      el("c-row", { icon: "laptop", title: "Let programs use AI", meta: s.endpoint.port ? `http://127.0.0.1:${s.endpoint.port}/v1` : "Off",
        end: toggle("Let programs use AI", Boolean(s.endpoint.port), (on) => act(ask({ do: "endpoint", on }))) }),
      ...programs,
      s.keys.length || localModels().some((m) => m.ready) ? rowOf({ icon: "plus", title: "Add a program", action: "Add", onaction: addProgram }) : null) : null,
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

// AI's first page, and its settings (docs/design/ai.md): the models on this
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

// a row of the kit's, and what its button does
function rowOf({ onaction, ...is }) {
  const row = el("c-row", is);
  row.onaction = onaction;
  return row;
}

// how it runs here, in the words a person choosing needs
function runs(m) {
  const { suits, looked } = ai.state.local;
  if (!looked) return "";
  if (!suits) return "Needs more memory than this computer has";
  return m.id === suits ? "" : "Better answers, half as fast";
}

function modelRow(m) {
  const getting = ai.state.local.getting === m.id;
  const bar = el("progress", { className: "ai-progress", max: m.size, value: m.got, ariaLabel: `${m.name} downloaded` });
  const row = el("c-row", { icon: "spark", title: m.name });
  const facts = () => [m.got && !m.ready ? `${size(m.got)} of ${size(m.size)}` : size(m.size), m.licence, m.ready || getting ? "" : runs(m), m.missing && !getting ? `${size(m.missing)} more free space needed` : ""].filter(Boolean).join(" · ");
  const remove = () => confirmPopup({ title: `Remove ${m.name}?`, text: `${size(m.got)} on this device is freed.`, yes: "Remove", onyes: () => ask({ do: "removeModel", model: m.id }).then(reload) });
  const [action, does] = m.ready ? ["Remove", remove]
      : getting ? ["Pause", () => ask({ do: "pause" }).catch(fail)]
      : ai.state.local.getting ? [] // one at a time
      : [m.got ? "Resume" : "Download", () => act((ai.state.settings.on ? Promise.resolve() : setOn(true)).then(() => ask({ do: "get", model: m.id })))];
  // what came of a paused one is the person's to free
  const part = m.got && !m.ready && !getting;
  if (part) row.onaction2 = remove;
  row.onaction = does;
  row.update({ action, ...(part ? { action2: "Remove" } : {}), meta: facts(), ...(m.id === ai.state.local.suits ? { badge: "Suits this computer" } : {}) });
  const item = el("div", { className: "ai-model" }, row, getting || (m.got && !m.ready) ? bar : null);
  item.progress = () => { bar.value = m.got; const t = row.querySelector(".meta"); if (t) t.textContent = facts(); };
  return item;
}

// Until there is something to answer: a provider key, or the model being
// downloaded from Settings. Off with something there: only on again
export function start() {
  const { local, settings, keys } = ai.state;
  const title = (text) => el("h1", { className: "ai-title", text });
  if (!settings.on && (keys.length || ai.state.chatgpt.signedIn || localModels().some((m) => m.ready))) {
    return el("div", { className: "ai-start" }, title("AI is off"), el("c-button", { label: "Turn on AI", full: true, onclick: () => act(setOn(true)) }));
  }
  const some = localModels().find((m) => m.id === local.getting || m.got);
  if (settings.on && some) {
    const row = modelRow(some);
    const box = el("div", { className: "ai-start" }, title(local.getting ? "Downloading" : "Download paused"), el("div", { className: "card rows" }, row),
      el("c-button", { label: "Add a provider key", variant: "quiet", onclick: () => addKey() }));
    box.progress = row.progress;
    return box;
  }
  const form = keyForm(async () => { await setOn(true); await reload(); });
  return el("div", { className: "ai-start" }, title("Add a provider key"), form.el, form.save, chatgptButton());
}

// Answers on the person's own ChatGPT plan: signed in to in their browser, by this press only
const signIn = () => (ai.state.settings.on ? Promise.resolve() : setOn(true)).then(() => ask({ do: "chatgptSignIn" })).catch(fail).then(reload);
const signOut = () => ask({ do: "chatgptSignOut" }).then(reload);
const useIt = () => ask({ do: "chatgptAccept" }).then(reload);
const whose = () => ai.state.chatgpt.email ?? "OpenAI did not say whose account it is";
// whose account it is, seen before its first use: another person may have finished the sign-in
ai.came = () => {
  if (!ai.state.chatgpt.confirm) return;
  const p = popup({ title: "Use this ChatGPT account?", className: "small",
    body: el("p", { className: "c-popup-text", text: whose() }),
    foot: [cancel(() => { p.close(); act(ask({ do: "chatgptSignOut" })); }), el("c-button", { label: "Use account", size: "small", onclick: () => { p.close(); act(ask({ do: "chatgptAccept" })); } })] });
};
const REMOVED = "A removed device may still be signed in. Disconnect Commonty in ChatGPT's settings";
ai.removed = () => {
  if (!ai.state.chatgpt.removed) return;
  const p = popup({ title: "Disconnect Commonty in ChatGPT", className: "small",
    body: el("p", { className: "c-popup-text", text: REMOVED }),
    foot: [el("c-button", { label: "Done", size: "small", onclick: () => { p.close(); act(ask({ do: "chatgptSeen" })); } })] });
};

function chatgptButton() {
  return ai.state.chatgpt.waiting
    ? el("c-button", { label: "Cancel sign-in", variant: "quiet", onclick: () => act(ask({ do: "chatgptCancel" })) })
    : el("c-button", { label: "Continue with ChatGPT", variant: "secondary", full: true, onclick: signIn });
}

function chatgptRow() {
  const { signedIn, confirm, email, waiting, said } = ai.state.chatgpt;
  const sent = "Sent to OpenAI: chats that use it, and a random id for this device";
  if (signedIn) {
    return rowOf({ icon: "spark", title: "ChatGPT", meta: [email, sent].filter(Boolean).join(" · "), action: "Sign out",
      onaction: () => confirmPopup({ title: "Sign out of ChatGPT?", text: "Chats that use it wait until another model is picked.", yes: "Sign out", onyes: signOut }) });
  }
  if (confirm) {
    return rowOf({ icon: "spark", title: "ChatGPT", meta: whose(), action: "Use account", onaction: useIt, action2: "Cancel", onaction2: signOut });
  }
  return waiting ? rowOf({ icon: "spark", title: "ChatGPT", meta: "Finish signing in in your browser", action: "Cancel", onaction: () => act(ask({ do: "chatgptCancel" })) })
    : rowOf({ icon: "spark", title: "ChatGPT", meta: said || sent, action: "Continue with ChatGPT", onaction: signIn });
}

// what OpenAI has not confirmed, and what only the person can do there
function chatgptLeft() {
  const { unconfirmed, removed } = ai.state.chatgpt;
  return [
    unconfirmed ? rowOf({ icon: "warn", title: "Sign-out not confirmed by OpenAI", meta: "Disconnect Commonty in ChatGPT's settings" }) : null,
    removed ? rowOf({ icon: "warn", title: "Disconnect Commonty in ChatGPT", meta: REMOVED, action: "Done", onaction: () => act(ask({ do: "chatgptSeen" })) }) : null,
  ].filter(Boolean);
}

const cancel = (close) => el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: close });

// what a subscription is called, for who would expect it to answer here
const PLANS = { anthropic: "A Claude plan", openai: "A ChatGPT plan" };

function keyForm(added, size) {
  const { providers } = ai.state;
  const sel = el("c-select", { label: "Provider", value: providers[0].id, options: providers.map((p) => ({ value: p.id, label: p.name })) });
  const secret = el("c-field", { label: "Key", type: "password" });
  const base = el("c-field", { label: "Address", type: "url", placeholder: "https://…/v1" });
  const where = el("p", { className: "c-popup-text ai-keysat" });
  const show = () => {
    const p = providers.find((x) => x.id === sel.value);
    base.hidden = !p.custom;
    where.hidden = !p.keysAt;
    where.textContent = `Get a key at ${p.keysAt}.${PLANS[p.id] ? ` ${PLANS[p.id]} does not include one.` : ""}`;
  };
  sel.onchange = show;
  show();
  const save = el("c-button", { label: "Add key", ...(size ? { size } : { full: true }), onclick: async () => {
    save.disabled = true;
    // the page holds the key no longer than this, added or not
    const typed = secret.value;
    secret.value = "";
    try {
      await ask({ do: "addKey", provider: sel.value, secret: typed, base: base.hidden ? null : base.value });
      toast("Key added");
      await added();
    } catch (e) { fail(e); } finally { save.disabled = false; }
  } });
  return { el: el("div", { className: "ai-form" }, sel, base, secret, where), save, secret };
}

export function addKey() {
  const form = keyForm(() => { p.close(); return reload(); }, "small");
  const p = popup({ title: "Add a provider key", body: form.el, foot: [cancel(() => p.close()), form.save], onclose: () => { form.secret.value = ""; } });
  form.secret.focus();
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
    s.local.offered ? section("Models on this device", ...[...localModels()].sort((a, b) => (b.id === s.local.suits) - (a.id === s.local.suits)).map(modelRow)) : null,
    section("ChatGPT plan", chatgptRow(), ...chatgptLeft()),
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

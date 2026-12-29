// AI's first page, and its settings (docs/design/ai.md): the models on this
// device and the person's boxes, provider keys, and programs on this computer. The account's
// choices, the same on every device; the models and the address for
// programs are this device's. A key is pasted once and never shown again:
// only its last four characters come back
"use strict";

import { el } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { fail, size, toast, when } from "../../app.js";
import { memoryRows } from "./memory.js";
import { APPS, ai, answerers, ask, loadChats, loadState, boxes, localModels, montyPin, montyValue, mayGo, readyBox, readyModel, setMonty, setThings } from "./state.js";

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
  const { suits } = ai.state.local;
  if (!suits) return "Needs more memory than this computer has";
  return m.id === suits ? "" : "Better answers, half as fast";
}

const minutes = (seconds) => `${Math.max(1, Math.round(seconds / 60))} min`;
// said before it is asked for; the line here is not measured first, as that would ask the network for something
const takes = (m) => `${minutes((m.size - m.got) * 8 / 100e6)} at 100 Mbit/s`;
// how fast it comes, from the last ten seconds and never less than two
let came = [];
function left(m) {
  const now = performance.now();
  if (came.at(-1)?.id !== m.id || came.at(-1).got > m.got) came = [];
  came = [...came.filter((c) => now - c.at < 10_000), { id: m.id, at: now, got: m.got }];
  const [first, last] = [came[0], came.at(-1)];
  return last.at - first.at > 2000 && last.got > first.got ? `${minutes((m.size - m.got) / ((last.got - first.got) / (last.at - first.at)) / 1000)} left` : "";
}

// on the first page, what a new person asks; the licence is in Settings
function modelRow(m, first = false) {
  const getting = ai.state.local.getting === m.id;
  const bar = el("progress", { className: "ai-progress", max: m.size, value: m.got, ariaLabel: `${m.name} downloaded` });
  const row = el("c-row", { icon: "spark", title: m.name });
  const facts = () => [m.got && !m.ready ? `${size(m.got)} of ${size(m.size)}` : size(m.size), getting ? left(m) : m.ready ? "" : takes(m), first ? "No account needed" : m.licence, m.ready || getting ? "" : runs(m), m.missing && !getting ? `${size(m.missing)} more free space needed` : ""].filter(Boolean).join(" · ");
  const remove = () => confirmPopup({ title: `Remove ${m.name}?`, text: `${size(m.got)} on this device is freed.`, yes: "Remove", onyes: () => ask({ do: "removeModel", model: m.id }).then(reload) });
  const [action, does] = m.ready ? ["Remove", remove]
      : getting ? ["Pause", () => ask({ do: "pause" }).catch(fail)]
      : ai.state.local.getting ? [] // one at a time
      : [m.got ? "Resume" : "Download", () => act((ai.state.settings.on ? Promise.resolve() : setOn(true)).then(() => ask({ do: "get", model: m.id })))];
  // what came of a paused one is the person's to free
  const part = m.got && !m.ready && !getting;
  if (part) row.onaction2 = remove;
  row.onaction = does;
  row.update({ action, ...(part ? { action2: "Remove" } : {}), meta: facts(), ...(m.id === ai.state.local.suits && !first ? { badge: "Suits this computer" } : {}) });
  const item = el("div", { className: "ai-model" }, row, getting || (m.got && !m.ready) ? bar : null);
  item.progress = () => { bar.value = m.got; const t = row.querySelector(".meta"); if (t) t.textContent = facts(); };
  return item;
}

// AI on a box: the switch, and its model while it is on
function boxRows(b) {
  return [el("c-row", { icon: "box", title: `AI on ${b.name}`, meta: "Reads a chat while it answers",
    end: toggle(`AI on ${b.name}`, b.on, (on) => act(ask({ do: on ? "boxOn" : "boxOff", box: b.id }))) }), b.on ? boxRow(b) : null];
}

// a box's model; what it got is read again while it downloads (boxes.rs)
function boxRow(b) {
  const m = b.model;
  const to = (what) => act(ask({ do: what, box: b.id }));
  const [action, onaction] = m.ready ? ["Remove", () => confirmPopup({ title: `Remove ${m.name}?`, text: `${size(m.size)} on ${b.name} is freed.`, yes: "Remove", onyes: () => ask({ do: "boxRemove", box: b.id }).then(reload) })]
    : b.getting ? ["Pause", () => to("boxStop")]
    : [m.got ? "Resume" : "Download", () => act((ai.state.settings.on ? Promise.resolve() : setOn(true)).then(() => ask({ do: "boxGet", box: b.id })))];
  const row = rowOf({ icon: "spark", title: m.name, action, onaction,
    meta: [b.name, m.got && !m.ready ? `${size(m.got)} of ${size(m.size)}` : size(m.size), m.ready || b.getting ? "" : takes(m), m.licence].filter(Boolean).join(" · ") });
  const item = el("div", { className: "ai-model" }, row,
    b.getting || (m.got && !m.ready) ? el("progress", { className: "ai-progress", max: m.size, value: m.got, ariaLabel: `${m.name} downloaded` }) : null,
    b.error ? el("c-notice", { tone: "warn", text: b.error }) : null);
  item.progress = () => {};
  return item;
}

// Until there is something to answer: this computer's own model, which needs
// no account, a box's, or a provider key. Off with something there: only on again
export function start() {
  const { local, settings, keys } = ai.state;
  const title = (text) => el("h1", { className: "ai-title", text });
  if (!settings.on && (keys.length || ai.state.chatgpt.signedIn || readyModel() || readyBox())) {
    return el("div", { className: "ai-start" }, title("AI is off"), el("c-button", { label: "Turn on AI", full: true, onclick: () => act(setOn(true)) }));
  }
  const some = localModels().find((m) => m.id === local.getting || m.got);
  const onBox = boxes().find((b) => b.getting || (b.model?.got && !b.model.ready));
  if (settings.on && (some || onBox)) {
    const row = some ? modelRow(some, true) : boxRow(onBox);
    const box = el("div", { className: "ai-start" }, title((some ? local.getting : onBox.getting) ? "Downloading" : "Download paused"), el("div", { className: "card rows" }, row),
      el("c-button", { label: "Add a provider key", variant: "quiet", onclick: () => addKey() }), ...chatgptWay());
    box.progress = row.progress;
    return box;
  }
  const own = localModels().find((m) => m.id === local.suits);
  const ways = [...(own ? [modelRow(own, true)] : []), ...boxes().flatMap(boxRows).filter(Boolean)];
  if (ways.length) {
    return el("div", { className: "ai-start" }, title("Download a model"), el("div", { className: "card rows" }, ...ways),
      el("c-button", { label: "Add a provider key", variant: "quiet", onclick: () => addKey({ first: true }) }), ...chatgptWay());
  }
  const form = keyForm(async () => { await setOn(true); await reload(); });
  return el("div", { className: "ai-start" }, title("Add a provider key"), form.el, form.save, ...chatgptWay());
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

// an answer of OpenAI's that is not known here: its line, and Copy details with what tells what it was. No
// token is in either (chatgpt.rs)
export function chatgptUnknown() {
  const { unknown } = ai.state.chatgpt;
  return unknown ? el("c-notice", { tone: "warn", failure: { text: unknown.line, plain: unknown.line, causes: unknown.details.split("\n") } }) : null;
}

const NEW = "New, and may not work yet";
function chatgptWay() {
  return [chatgptButton(), el("p", { className: "c-popup-text ai-keysat", text: NEW }), chatgptUnknown()].filter(Boolean);
}

function chatgptButton() {
  return ai.state.chatgpt.waiting
    ? el("c-button", { label: "Cancel sign-in", variant: "quiet", onclick: () => act(ask({ do: "chatgptCancel" })) })
    : el("c-button", { label: "Continue with ChatGPT", variant: "secondary", full: true, onclick: signIn });
}

function chatgptRow() {
  const { signedIn, confirm, email, waiting, said } = ai.state.chatgpt;
  const sent = "Sent to OpenAI: chats that use it, and a random id for this device";
  const fresh = { badge: "New", badgeTone: "blue" };
  if (signedIn) {
    return rowOf({ icon: "spark", title: "ChatGPT", meta: [email, sent].filter(Boolean).join(" · "), action: "Sign out",
      onaction: () => confirmPopup({ title: "Sign out of ChatGPT?", text: "Chats that use it wait until another model is picked.", yes: "Sign out", onyes: signOut }) });
  }
  if (confirm) {
    return rowOf({ icon: "spark", title: "ChatGPT", meta: whose(), action: "Use account", onaction: useIt, action2: "Cancel", onaction2: signOut });
  }
  return waiting ? rowOf({ icon: "spark", title: "ChatGPT", meta: "Finish signing in in your browser", action: "Cancel", onaction: () => act(ask({ do: "chatgptCancel" })) })
    : rowOf({ icon: "spark", title: "ChatGPT", ...fresh, meta: said || `${NEW}. ${sent}`, action: "Continue with ChatGPT", onaction: signIn });
}

// what OpenAI has not confirmed, and what only the person can do there
function chatgptLeft() {
  const { unconfirmed, removed } = ai.state.chatgpt;
  return [
    chatgptUnknown(),
    unconfirmed ? rowOf({ icon: "warn", title: "Sign-out not confirmed by OpenAI", meta: "Disconnect Commonty in ChatGPT's settings" }) : null,
    removed ? rowOf({ icon: "warn", title: "Disconnect Commonty in ChatGPT", meta: REMOVED, action: "Done", onaction: () => act(ask({ do: "chatgptSeen" })) }) : null,
  ].filter(Boolean);
}

// Who answers as Monty; until it is picked, whoever the last chat asked
const LIKE = "like", UNREAD = "unread";
function montyRow() {
  const { pin: monty, known } = ai.state.monty;
  const now = !known ? UNREAD : monty ? montyValue(monty) : LIKE;
  const like = { value: LIKE, label: "Same as your last chat" };
  const first = known ? [like] : [{ value: UNREAD, label: "Pick one", disabled: true }, like];
  const sel = el("c-select", { className: "ai-monty", label: "Monty answers with", bare: true, size: "small", options: first, value: known ? LIKE : UNREAD });
  sel.onchange = () => act(setMonty(sel.value === LIKE ? null : montyPin(sel.value)));
  answerers().then((opts) => {
    // one that is gone stays chosen: nothing takes its place unasked
    const gone = known && now !== LIKE && !opts.some((o) => o.value === now) ? [{ value: now, label: `${monty.model ?? (now === "own" ? "Your box" : "This device")} · not ready` }] : [];
    sel.update({ options: [...first, ...opts, ...gone], value: now });
  }).catch(fail);
  return el("c-row", { icon: "spark", title: "Monty answers with", meta: "A provider or ChatGPT gets your question, the conversation and the app's name", end: sel });
}

// Which of the person's own things a chat may look in, and who may be given what it finds
function thingsRow([app, { name, icon }]) {
  const sel = el("c-select", { className: "ai-monty", label: `${name} in a chat`, bare: true, size: "small", value: mayGo(app),
    options: [{ value: "off", label: "Off" }, { value: "own", label: "Your devices and boxes" }, { value: "all", label: "Providers and ChatGPT too" }] });
  sel.onchange = () => act(setThings(app, sel.value));
  return el("c-row", { icon, title: name, end: sel });
}

const cancel = (close) => el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: close });

// what a subscription is called, for who would expect it to answer here
const PLANS = { anthropic: "A Claude plan", openai: "A ChatGPT plan" };

function keyForm(added, size) {
  const { providers } = ai.state;
  const sel = el("c-select", { label: "Provider", value: providers[0].id, options: providers.map((p) => ({ value: p.id, label: p.name })) });
  const secret = el("c-field", { label: "Key", type: "password" });
  const name = el("c-field", { label: "Name", placeholder: "Optional" });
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
      await ask({ do: "addKey", provider: sel.value, secret: typed, name: name.value, base: base.hidden ? null : base.value });
      toast("Key added");
      await added();
    } catch (e) { fail(e); } finally { save.disabled = false; }
  } });
  return { el: el("div", { className: "ai-form" }, sel, base, secret, name, where), save, secret };
}

// the first one turns AI on
export function addKey({ first = false } = {}) {
  const form = keyForm(async () => { p.close(); if (first) await setOn(true); return reload(); }, "small");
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
    section("AI", el("c-row", { icon: "power", title: "Use AI", end: toggle("Use AI", s.settings.on, (on) => act(setOn(on))) }), ai.state.settings.on ? montyRow() : null),
    s.settings.on ? section("Your own things in a chat", ...Object.entries(APPS).map(thingsRow)) : null,
    s.settings.on ? section("Memory", ...memoryRows()) : null,
    boxes().length ? section("Models on your boxes", ...boxes().flatMap(boxRows).filter(Boolean)) : null,
    s.local.offered ? section("Models on this device", ...[...localModels()].sort((a, b) => (b.id === s.local.suits) - (a.id === s.local.suits)).map((m) => modelRow(m))) : null,
    section("ChatGPT plan", chatgptRow(), ...chatgptLeft()),
    section("Provider keys", ...keys, rowOf({ icon: "plus", title: "Add a key", action: "Add", onaction: () => addKey() })),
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

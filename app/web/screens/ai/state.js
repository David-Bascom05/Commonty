// What AI's screens share (docs/design/ai.md, Chat): what was last read of
// the app, the answers being written, and the words typed and not sent.
// All of it is a sitting's: a lock empties it (forgetSession)
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail, toast } from "../../app.js";

export const ask = (action) => invoke("ai", { action });

export const ai = {
  state: null,           // settings, keys, programs, this device's models
  chats: null,           // the recents, newest first
  projects: [],          // { id, name }, by name
  project: new Map(),    // project id -> its name, instructions and files (without their words)
  told: null,            // a project's instructions typed and not saved yet: { save, timer }
  opened: new Map(),     // chat id -> { meta, records: Map, leaf }
  live: new Map(),       // answer id -> { chat, id, text } being written
  names: new Map(),      // key id -> its provider's models
  drop: null,            // the composer's own for files dragged over the window, while a chat is shown
  draw: null,            // the page's redraw, while one of AI's is shown
  came: null,            // whose ChatGPT account came is shown, before it is used
  removed: null,         // a removed device had a ChatGPT sign-in: what is the person's to do
};

export const localModels = () => ai.state?.local?.models ?? [];
export const readyModel = () => localModels().find((m) => m.ready) ?? null;
// the person's own boxes that can hold a model: off until they turn it on
export const boxes = () => (ai.state?.boxes ?? []).filter((b) => b.up && (b.model || !b.on));
export const readyBox = () => boxes().find((b) => b.model?.ready) ?? null;
export const modelName = (id) => [...localModels(), ...boxes().map((b) => b.model).filter(Boolean)].find((m) => m.id === id)?.name ?? id;
export const canAnswer = () => Boolean(ai.state?.settings?.on && (readyModel() || readyBox() || ai.state.keys.length || ai.state.chatgpt.signedIn));

export const CHATGPT = "chatgpt";
// a choice of who answers, as a chat keeps it, and as an option's value
export const pinOf = (value) => {
  const [provider, model] = (value ?? "").split("\n");
  return provider === "own" ? { routes: ["own"] } : provider ? { provider, model } : {};
};
export const valueOf = (p) => (p?.provider ? `${p.provider}\n${p.model}` : p?.routes?.[0] === "own" ? "own" : "");
// two keys of one name are told apart by their last characters
export const keyName = (k) => (ai.state.keys.some((o) => o !== k && o.name === k.name) ? `${k.name} …${k.last4}` : k.name);
// all that can answer: the person's box, this device's model, and each key's and plan's models, asked for once
export async function answerers(failed = () => {}) {
  const box = readyBox(), own = readyModel();
  const opts = box ? [{ value: "own", label: `${box.model.name} · your box` }] : [];
  if (own) opts.push({ value: "", label: `${own.name} · this device` });
  for (const k of ai.state?.keys ?? []) {
    if (!ai.names.has(k.id)) {
      try { ai.names.set(k.id, (await ask({ do: "models", key: k.id })).models); } catch { continue; }
    }
    for (const m of ai.names.get(k.id)) opts.push({ value: `${k.id}\n${m}`, label: `${m} · ${keyName(k)}` });
  }
  if (ai.state?.chatgpt.signedIn) {
    if (!ai.names.has(CHATGPT)) {
      try { const r = await ask({ do: "models", key: CHATGPT }); ai.names.set(CHATGPT, r.models.map((m) => [m, r.named[m]])); } catch (e) { failed(e); }
    }
    for (const [m, name] of ai.names.get(CHATGPT) ?? []) opts.push({ value: `${CHATGPT}\n${m}`, label: `${name} · ChatGPT` });
  }
  return opts;
}

// Who answers as Monty. His choice names this device, as none is "like your last chat"
export const montyPin = (value) => (value === "" ? { routes: ["device"] } : pinOf(value));
export const montyValue = (p) => (p?.routes?.[0] === "device" ? "" : valueOf(p));
export const setMonty = (pin) => ask({ do: "set", monty: pin }).then((r) => { ai.state.monty = r.monty; });
// the others to offer when `failed` (an option's value) did not answer: the first of each box, device, key and plan. None failed (null): all of those
export function others(opts, failed) {
  const of = (v) => v.split("\n")[0];
  const seen = new Set(failed === null ? [] : [of(failed)]);
  return opts.filter((o) => !seen.has(of(o.value)) && seen.add(of(o.value)));
}

export async function loadState() { ai.state = await ask({ do: "state" }); }
export async function loadChats() { const r = await ask({ do: "chats" }); ai.chats = r.chats; ai.projects = r.projects; }
// one there keeps its object, which its page draws from
export async function loadProject(id) { const r = await ask({ do: "project", id }); ai.project.set(id, Object.assign(ai.project.get(id) ?? {}, r)); }
export async function openChat(id) {
  const r = await ask({ do: "open", chat: id });
  const records = new Map(r.records.map((x) => [x.id, x]));
  let leaf = r.leaf;
  for (const w of r.writing ?? []) {
    // the words since are in its events; never fewer than are shown
    const text = words(w);
    const at = ai.live.get(w.id);
    if (!at || at.text.length < text.length) ai.live.set(w.id, { since: w.at * 1000, sources: w.sources, without: w.without, ...at, chat: id, id: w.id, parent: w.parent, text });
    records.delete(w.id);
    leaf = w.parent;
  }
  ai.opened.set(id, { meta: r.meta, records, leaf, refused: [] });
  await loadShares(id);
}
// the copies of the opened chat that a space said no to
export async function loadShares(id) {
  const c = ai.opened.get(id);
  if (c?.meta.shared?.length) c.refused = await ask({ do: "shares", chat: id }).then((r) => r.refused, () => []);
}

export const words = (r) => r.parts?.filter((p) => p.type === "text").map((p) => p.text).join("\n") ?? "";

window.addEventListener("commonty-ai", ({ detail: d }) => {
  if (d.aloud) return; // voice.js hears it
  if (d.local) {
    if (d.error) toast(d.error, "error");
    if (d.chatgpt) ai.names.delete("chatgpt"); // another account, other models
    loadState().then(() => {
      ai.draw?.();
      if (d.chatgpt) ai.came?.();
      if (d.removed) ai.removed?.();
    }).catch(fail);
    return;
  }
  if (d.download) {
    const m = localModels().find((x) => x.id === d.download.id);
    if (m) m.got = d.download.got;
    ai.draw?.("download");
    return;
  }
  if (d.reading) { ai.draw?.("reading", d.reading); return; }
  if (d.done) {
    const c = ai.opened.get(d.chat);
    if (c) { c.records.set(d.done.id, d.done); c.leaf = d.done.id; }
    ai.live.delete(d.id);
    if (d.kept) fail(`The answer was not saved: ${d.kept}`);
    ai.draw?.();
    return;
  }
  const at = ai.live.get(d.id) ?? { chat: d.chat, id: d.id, text: "" };
  at.text = d.whole ?? at.text + (d.text ?? "");
  at.far = d.far ?? at.far;
  at.thinking ||= Boolean(d.thinking);
  // until its next words
  at.searching = Boolean(d.searching) || (Boolean(at.searching) && !d.text);
  if ("looking" in d) at.looking = d.looking;
  if (d.without) at.without = d.without;
  if (d.source) at.sources = [...(at.sources ?? []), d.source];
  ai.live.set(d.id, at);
  ai.draw?.("words", at);
});

// Words typed and not sent, saved as they are typed: a chat's, or the next
// new one's (null), which the app gives its id with them. One save after the other, each on the stamp the last gave
const drafts = new Map();
export function draft(chat) {
  const key = chat ?? "";
  if (!drafts.has(key)) drafts.set(key, new Draft(chat));
  return drafts.get(key);
}

class Draft {
  constructor(chat) {
    Object.assign(this, { chat, asked: null, text: null, on: null, typed: false, timer: 0, last: Promise.resolve(), refused: null, said: null });
  }
  // what was saved, unless something was typed since
  async read() {
    this.asked ??= ask({ do: "drafted", chat: this.chat ?? undefined }).then((r) => {
      this.chat = r.chat;
      this.on = r.on;
      this.text ??= r.text;
    }).catch((e) => { this.asked = null; throw e; });
    await this.asked;
    return this.text;
  }
  type(text) {
    this.text = text;
    this.typed = true;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.save(), 400);
  }
  save() {
    clearTimeout(this.timer);
    this.last = this.last.then(async () => {
      if (!this.typed) return;
      this.typed = false;
      try {
        await this.read();
        this.on = (await ask({ do: "draft", chat: this.chat, text: this.text, on: this.on })).on;
        this.refused = null;
      } catch (e) {
        this.typed = true;
        this.refused = String(e?.message ?? e);
      }
      this.said?.();
    });
    return this.last;
  }
  // sent: the app let it go with the message, and the next new chat is another
  sent() {
    if (drafts.get("") === this) { drafts.delete(""); drafts.set(this.chat, this); }
    Object.assign(this, { text: "", on: null, typed: false, refused: null });
  }
}

// a chat deleted: what was typed in it is not saved again
export function dropDraft(chat) {
  const d = drafts.get(chat);
  if (d) { clearTimeout(d.timer); d.typed = false; drafts.delete(chat); }
}

// what was typed is with the app before a lock, a close or a quit
export const sendNow = () => Promise.all([...[...drafts.values()].map((d) => d.save()), ai.told?.save()]);

// a lock: nothing of the person's stays in the page
export function forgetSession() {
  for (const d of drafts.values()) clearTimeout(d.timer);
  drafts.clear();
  clearTimeout(ai.told?.timer);
  Object.assign(ai, { state: null, chats: null, projects: [], project: new Map(), told: null, opened: new Map(), live: new Map(), names: new Map(), draw: null });
}

// a file given to a chat or a project: read on this device, and only its words are kept
export const MOST_FILE = 32 * 1024 * 1024;
export const dataOf = (f) => new Promise((yes, no) => { const rd = new FileReader(); rd.onload = () => yes(String(rd.result).split(",")[1] ?? ""); rd.onerror = () => no(new Error(`${f.name} can't be opened`)); rd.readAsDataURL(f); });
export const fileChip = (f, off) => el("span", { className: "ai-file" }, icon("file", 16), el("span", { className: "ai-name", text: f.name, title: f.name }),
  off ? el("c-iconbutton", { icon: "x", label: `Remove ${f.name}`, size: "small", onclick: off }) : f.cut ? el("span", { className: "ai-cut", text: "only its start" }) : null);

// Who is asked with a key looks at pictures; ChatGPT and the person's own hardware take none
export const looks = (pin) => Boolean(pin?.provider && pin.provider !== CHATGPT);
// What of a chat the provider `name` was never sent: all since its last answer in it. An answer from before a picture was given says nothing of the picture
export const newTo = (name, path) => path.slice(path.findLastIndex((r) => r.provenance?.route === "provider" && r.provenance.name === name) + 1);
// A picture as it goes: drawn anew, so that where and with what it was taken stays here, and no larger than is looked at
export async function pictureOf(f) {
  const i = el("img", { src: `data:${f.type};base64,${await dataOf(f)}` });
  try { await i.decode(); } catch { throw new Error(`${f.name} can't be opened`); }
  const by = Math.min(1, 2048 / Math.max(i.naturalWidth, i.naturalHeight)), c = document.createElement("canvas");
  c.width = Math.max(1, Math.round(i.naturalWidth * by));
  c.height = Math.max(1, Math.round(i.naturalHeight * by));
  const g = c.getContext("2d");
  g.fillStyle = "#fff"; // under what is see-through
  g.fillRect(0, 0, c.width, c.height);
  g.drawImage(i, 0, 0, c.width, c.height);
  return { mime: "image/jpeg", data: c.toDataURL("image/jpeg", 0.9).split(",")[1] };
}

// The person's own apps a question can be asked of: how a thing of each is opened, and its name where it has none
export const APPS = {
  files: { name: "Files", icon: "file", none: "File", open: (id) => ["file", { name: id }] },
  pages: { name: "Pages", icon: "text", none: "Untitled", open: (id) => ["pages", { page: id }] },
  mail: { name: "Mail", icon: "mail", none: "(no subject)", open: (id) => ["mail", { open: id }] },
};
// what may be looked through of them: where the person's own hardware answers, or a provider does
export const mayGo = (app) => { const r = ai.state?.settings.services?.[app]; return !r?.on ? "off" : r.providers ? "all" : "own"; };
export const asked = (provider) => Object.keys(APPS).filter((a) => (provider ? mayGo(a) === "all" : mayGo(a) !== "off"));
export const setThings = (app, to) => ask({ do: "set", things: { [app]: to } }).then((r) => { ai.state.settings = r.settings; });

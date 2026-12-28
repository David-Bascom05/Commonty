// What AI's screens share (docs/design/ai.md, Chat): what was last read of
// the app, the answers being written, and the words typed and not sent.
// All of it is a sitting's: a lock empties it (forgetSession)
"use strict";

import { invoke, fail, toast } from "../../app.js";

export const ask = (action) => invoke("ai", { action });

export const ai = {
  state: null,           // settings, keys, programs, this device's models
  chats: null,           // the recents, newest first
  opened: new Map(),     // chat id -> { meta, records: Map, leaf }
  live: new Map(),       // answer id -> { chat, id, text } being written
  names: new Map(),      // key id -> its provider's models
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

export async function loadState() { ai.state = await ask({ do: "state" }); }
export async function loadChats() { ai.chats = (await ask({ do: "chats" })).chats; }
export async function openChat(id) {
  const r = await ask({ do: "open", chat: id });
  const records = new Map(r.records.map((x) => [x.id, x]));
  let leaf = r.leaf;
  for (const w of r.writing ?? []) {
    // the words since are in its events; never fewer than are shown
    const text = words(w);
    const at = ai.live.get(w.id);
    if (!at || at.text.length < text.length) ai.live.set(w.id, { since: w.at * 1000, ...at, chat: id, id: w.id, parent: w.parent, text });
    records.delete(w.id);
    leaf = w.parent;
  }
  ai.opened.set(id, { meta: r.meta, records, leaf });
}

export const words = (r) => r.parts?.filter((p) => p.type === "text").map((p) => p.text).join("\n") ?? "";

window.addEventListener("commonty-ai", ({ detail: d }) => {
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
export const sendNow = () => Promise.all([...drafts.values()].map((d) => d.save()));

// a lock: nothing of the person's stays in the page
export function forgetSession() {
  for (const d of drafts.values()) clearTimeout(d.timer);
  drafts.clear();
  Object.assign(ai, { state: null, chats: null, opened: new Map(), live: new Map(), names: new Map(), draw: null });
}

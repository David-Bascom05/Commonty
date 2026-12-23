// AI (docs/design/ai.md, Chat): a calm reading column. The sidebar has New
// chat, Connectors, Recents and AI settings; the column shows the chat, its
// answers as plain text with their sources and where they ran, and the big
// composer. Answers stream in as the app tells them ('commonty-ai' events).
// Drawn at once from what this page last read, read again behind. Answers
// are text: no remote picture is ever loaded and links are shown with
// their whole address, never followed from here
"use strict";

import { el, icon } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, go, fail, toast, status } from "../../app.js";
import { aiVoice } from "./voice.js";

const ask = (action) => invoke("ai", { action });

let chats = null;          // the recents, as last read
let state = null;          // keys, settings, providers
const opened = new Map();  // chat id -> { meta, records: Map, leaf }
let live = null;           // { chat, id, text } of the answer streaming
let draw = null;           // the page's redraw, while shown
let waiting = [];          // asks of programs' agent sessions, answered here and nowhere else
let askTimer = null;
const models = new Map();  // key id -> model names
let pending = { provider: null, model: null };

const PLACE = { device: "This device", helpers: "Your", own: "Your box", family: "Family box", community: "Community box" };

// the faint line under an answer: where it ran, and what is not proven
export function provenanceLine(p) {
  if (!p) return "";
  const place = p.route === "provider" ? `${p.name} · your key` : p.route === "community" ? PLACE.community : `${PLACE[p.route] ?? ""} ${p.name}`.trim();
  const model = p.model ? p.model.id : p.providerModel ?? "";
  const bits = [place, model];
  if (p.proof === "promised") bits.push("signed image, not proven");
  if (p.leftOut?.length) bits.push(`${p.leftOut.join(", ")} left out`);
  return bits.filter(Boolean).join(" · ");
}

// links shown as their words and whole address, never followed
const plainLinks = (s) => s.replace(/!?\[([^\]]*)\]\(([^)\s]+)[^)]*\)/g, (_, t, u) => `${t} (${u})`);
const body = (text) => el("div", { className: "ai-text" }, markdown(plainLinks(text), { link: () => null }));
const text = (r) => r.parts?.filter((p) => p.type === "text").map((p) => p.text).join("\n") ?? "";

async function loadState() { state = await ask({ do: "state" }); return state; }
async function loadChats() { chats = (await ask({ do: "chats" })).chats; return chats; }
async function openChat(id) {
  const r = await ask({ do: "open", chat: id });
  opened.set(id, { meta: r.meta, records: new Map(r.records.map((x) => [x.id, x])), leaf: r.leaf });
}

function path(c) {
  const out = [];
  const seen = new Set();
  let at = c.records.get(c.leaf);
  while (at && !seen.has(at.id)) {
    seen.add(at.id);
    out.unshift(at);
    at = at.parent ? c.records.get(at.parent) : null;
  }
  return out;
}

const siblings = (c, r) => [...c.records.values()].filter((x) => (x.parent ?? null) === (r.parent ?? null)).sort((a, b) => a.at - b.at || a.id.localeCompare(b.id));

function leafUnder(c, id) {
  let at = id;
  for (;;) {
    const kids = [...c.records.values()].filter((x) => x.parent === at).sort((a, b) => b.at - a.at);
    if (!kids.length) return at;
    at = kids[0].id;
  }
}

window.addEventListener("commonty-ai", (e) => {
  const d = e.detail;
  if (d.text !== undefined) {
    if (!live || live.id !== d.id) live = { chat: d.chat, id: d.id, text: "" };
    live.text += d.text;
    const node = document.querySelector(`[data-live="${d.id}"] .ai-text`);
    if (node) { node.replaceWith(body(live.text)); return; }
  }
  if (d.done) {
    const c = opened.get(d.chat);
    if (c) { c.records.set(d.done.id, d.done); c.leaf = d.done.id; }
    if (live?.id === d.id) live = null;
    if (d.kept) fail(`The answer was not saved: ${d.kept}`);
  }
  draw?.();
});

// the where-it-runs picker in the composer: a key and its model
function picker(meta) {
  const keys = state?.keys ?? [];
  const pin = meta?.pin ?? {};
  const sel = el("select", { className: "ai-pick", ariaLabel: "Where it runs" });
  const fill = async () => {
    const opts = [];
    for (const k of keys) {
      let list = models.get(k.id);
      if (!list) {
        try { list = (await ask({ do: "models", key: k.id })).models; } catch { list = []; }
        models.set(k.id, list);
      }
      for (const m of list) opts.push(el("option", { value: `${k.id}\n${m}`, text: `${m} · ${k.name}` }));
    }
    sel.replaceChildren(...opts);
    const want = pin.provider && pin.model ? `${pin.provider}\n${pin.model}` : pending.model ? `${pending.provider}\n${pending.model}` : null;
    if (want && opts.some((o) => o.value === want)) sel.value = want;
    pick();
  };
  const pick = () => {
    const [provider, model] = (sel.value || "\n").split("\n");
    pending = { provider: provider || null, model: model || null };
  };
  sel.onchange = pick;
  if (keys.length) fill();
  return sel;
}

async function send(chatId, extra = {}) {
  const box = document.querySelector(".ai-composer textarea");
  const words = extra.regenerate ? "" : box?.value ?? "";
  const comp = document.querySelector(".ai-composer");
  const images = extra.regenerate ? [] : [...(comp?.images ?? [])];
  if (!extra.regenerate && !words.trim() && !images.length) return;
  const c = chatId ? opened.get(chatId) : null;
  const parent = extra.regenerate ? extra.parent : box?.dataset.editing ? (box.dataset.parent || null) : (c?.leaf ?? null);
  const pin = pending.model ? { provider: pending.provider, model: pending.model } : null;
  try {
    const r = await ask({ do: "send", chat: chatId ?? undefined, parent, text: words, images, regenerate: Boolean(extra.regenerate), pin });
    if (box) { box.value = ""; delete box.dataset.editing; delete box.dataset.parent; }
    if (comp) { comp.images = []; comp.querySelector(".ai-attached")?.replaceChildren(); }
    let oc = opened.get(r.chat);
    if (!oc) { oc = { meta: r.meta, records: new Map(), leaf: null }; opened.set(r.chat, oc); }
    oc.meta = r.meta;
    if (!extra.regenerate) oc.records.set(r.question, { id: r.question, parent, role: "user", parts: [{ type: "text", text: words }, ...images.map((i) => ({ type: "image", ...i }))], at: Date.now() / 1000 });
    oc.leaf = r.question;
    live = { chat: r.chat, id: r.answer, text: "" };
    if (!chats?.some((x) => x.id === r.chat)) chats = [{ id: r.chat, title: r.meta.title, at: r.meta.at }, ...(chats ?? [])];
    if (chatId !== r.chat) go("ai", { chat: r.chat }); else draw?.();
  } catch (e) { fail(e); }
}

function composer(chatId, meta, placeholder) {
  const box = el("textarea", { rows: 1, placeholder, ariaLabel: "Message", autofocus: true });
  const attached = el("div", { className: "ai-attached" });
  const wrap = el("div", { className: "ai-composer" });
  wrap.images = [];
  const fileIn = el("input", { type: "file", accept: "image/png,image/jpeg,image/webp,image/gif", multiple: true, hidden: true });
  fileIn.onchange = () => {
    for (const f of fileIn.files) {
      if (f.size > 8 * 1024 * 1024) { fail(`${f.name} is larger than 8 MB`); continue; }
      const rd = new FileReader();
      rd.onload = () => {
        const [head, data] = String(rd.result).split(",");
        wrap.images.push({ mime: head.slice(5, head.indexOf(";")), data });
        attached.append(el("img", { className: "ai-thumb", alt: f.name, src: rd.result }));
      };
      rd.readAsDataURL(f);
    }
    fileIn.value = "";
  };
  box.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(chatId); } });
  box.addEventListener("input", () => { box.style.height = "auto"; box.style.height = `${Math.min(box.scrollHeight, 260)}px`; });
  const streaming = live && live.chat === chatId;
  const act = streaming
    ? el("button", { type: "button", className: "ai-send", ariaLabel: "Stop", onclick: () => ask({ do: "stop", id: live.id }).catch(fail) }, icon("pause", 16))
    : el("button", { type: "button", className: "ai-send", ariaLabel: "Send", onclick: () => send(chatId) }, icon("up", 18));
  wrap.append(attached, box, el("div", { className: "ai-bar" },
    el("button", { type: "button", className: "ai-attach", ariaLabel: "Attach", onclick: () => fileIn.click() }, icon("plus", 16)),
    el("span", { className: "grow" }),
    state?.keys?.length ? picker(meta) : null,
    status?.voice ? el("button", { type: "button", className: "ai-icon", ariaLabel: "Talk", onclick: () => go("aiVoice", { chat: chatId }) }, icon("mic", 18)) : null,
    act), fileIn);
  return wrap;
}

function message(c, r, chatId, redraw) {
  if (r.role === "user") {
    const pics = (r.parts ?? []).filter((p) => p.type === "image").map((p) => el("img", { className: "ai-pic", alt: "Attached picture", src: `data:${p.mime};base64,${p.data}` }));
    return el("div", { className: "ai-you" }, pics.length ? el("div", { className: "ai-pics" }, ...pics) : null, text(r),
      el("button", { type: "button", className: "ai-edit", ariaLabel: "Edit", onclick: () => {
        const box = document.querySelector(".ai-composer textarea");
        if (!box) return;
        box.value = text(r);
        box.dataset.parent = r.parent ?? "";
        box.dataset.editing = "1";
        box.focus();
      } }, icon("label", 14)));
  }
  const sib = siblings(c, r);
  const at = sib.findIndex((x) => x.id === r.id);
  const sources = r.provenance?.used?.flatMap((u) => u.items.map((i) => `${u.service === "files" ? "" : `${u.service[0].toUpperCase()}${u.service.slice(1)} · `}${i}`)) ?? [];
  return el("div", { className: "ai-answer" },
    text(r) ? body(text(r)) : null,
    r.error ? el("p", { className: "ai-error", text: r.error }) : null,
    sources.length ? el("div", { className: "ai-sources" }, ...sources.map((s) => el("span", { className: "ai-source", text: s }))) : null,
    el("div", { className: "ai-foot" },
      r.provenance ? el("span", { className: "ai-where", text: provenanceLine(r.provenance) }) : null,
      el("span", { className: "grow" }),
      sib.length > 1 ? el("span", { className: "ai-branch" },
        el("button", { type: "button", ariaLabel: "Previous answer", disabled: at === 0, onclick: () => { c.leaf = leafUnder(c, sib[at - 1].id); redraw(); } }, "‹"),
        `${at + 1}/${sib.length}`,
        el("button", { type: "button", ariaLabel: "Next answer", disabled: at === sib.length - 1, onclick: () => { c.leaf = leafUnder(c, sib[at + 1].id); redraw(); } }, "›")) : null,
      el("button", { type: "button", className: "ai-icon small", ariaLabel: "Copy", onclick: async () => { try { await navigator.clipboard.writeText(text(r)); toast("Copied"); } catch { fail("Could not copy"); } } }, icon("copy", 14)),
      el("button", { type: "button", className: "ai-icon small", ariaLabel: "Answer again", onclick: () => send(chatId, { regenerate: true, parent: r.parent }) }, icon("recovery", 14))));
}

// the sidebar: New chat, Connectors, Recents, AI settings
export function sidebar(here, current) {
  const item = (label, ic, to, params, on) => el("a", { href: "#", className: `ai-nav${on ? " on" : ""}`, onclick: (e) => { e.preventDefault(); go(to, params); } }, icon(ic, 16), label);
  const recents = (chats ?? []).map((c) => el("a", { href: "#", className: `ai-recent${c.id === current ? " on" : ""}`, title: c.title,
    onclick: (e) => { e.preventDefault(); go("ai", { chat: c.id }); } }, c.title || "New chat"));
  return el("nav", { className: "ai-side", ariaLabel: "AI" },
    item("New chat", "plus", "ai", {}, here === "ai" && !current),
    item("Connectors", "all", "aiConnectors", {}, here === "connectors"),
    recents.length ? el("div", { className: "ai-side-head", text: "Recents" }) : null,
    el("div", { className: "ai-recents" }, ...recents),
    el("span", { className: "grow" }),
    item("AI settings", "spark", "settings", { tab: "ai" }, false));
}

function greeting() {
  const h = new Date().getHours();
  const part = h < 5 ? "evening" : h < 12 ? "morning" : h < 18 ? "afternoon" : "evening";
  return `Good ${part}, ${status?.username ?? ""}`.trim();
}

function suggest(words) {
  return el("button", { type: "button", className: "ai-chip", text: words, onclick: () => {
    const box = document.querySelector(".ai-composer textarea");
    if (box) { box.value = `${words} `; box.focus(); }
  } });
}

// What a program's agent session asks the member (Allow or Deny); never shown when there is none
function askCard() {
  if (!waiting.length) return null;
  const answer = async (a, allow) => {
    try { await ask({ do: "answerAsk", session: a.session, ask: a.ask, allow }); } catch (e) { fail(e); }
    waiting = (await ask({ do: "asks" }).catch(() => ({ asks: [] }))).asks;
    draw?.();
  };
  return el("div", { className: "ai-asks", role: "region", ariaLabel: "A program is asking" },
    ...waiting.map((a) => el("div", { className: "ai-askrow" },
      el("span", { className: "ai-ask-summary", text: `A program wants to: ${a.summary}` }),
      el("button", { type: "button", className: "c-btn primary", text: "Allow", onclick: () => answer(a, true) }),
      el("button", { type: "button", className: "c-btn", text: "Deny", onclick: () => answer(a, false) }))));
}

function pollAsks() {
  clearInterval(askTimer);
  const look = async () => {
    const got = (await ask({ do: "asks" }).catch(() => ({ asks: [] }))).asks;
    if (JSON.stringify(got) !== JSON.stringify(waiting)) { waiting = got; draw?.(); }
  };
  look();
  askTimer = setInterval(look, 2500);
}

export const ai = {
  frame: "app",
  service: "AI",
  search: false,
  render(p) {
    const chatId = p.chat ?? null;
    const page = el("div", { className: "ai-page" });
    const redraw = () => {
      const c = chatId ? opened.get(chatId) : null;
      const col = el("main", { className: "ai-main" });
      if (state && !state.keys.length) {
        col.classList.add("empty");
        col.append(el("h1", { className: "ai-hello", text: "Add a provider key to start" }),
          el("button", { type: "button", className: "c-btn primary", text: "Add a key", onclick: () => go("settings", { tab: "ai" }) }));
      } else if (!chatId) {
        col.classList.add("empty");
        col.append(el("h1", { className: "ai-hello", text: greeting() }), composer(null, null, "How can I help?"),
          el("div", { className: "ai-chips" }, suggest("Ask my files"), suggest("Write"), suggest("Code"), suggest("Plan a trip")));
      } else {
        const shown = c ? path(c) : [];
        const thread = el("div", { className: "ai-column" }, ...shown.map((r) => message(c, r, chatId, redraw)));
        if (live && live.chat === chatId) thread.append(el("div", { className: "ai-answer", dataset: { live: live.id } }, body(live.text || "…")));
        const scroller = el("div", { className: "ai-scroll" }, thread);
        col.append(scroller, composer(chatId, c?.meta, "Reply…"),
          c ? el("button", { type: "button", className: "ai-delete", ariaLabel: "Delete this chat", onclick: () => removeChat(chatId) }, icon("trash", 16)) : null);
        requestAnimationFrame(() => { scroller.scrollTop = scroller.scrollHeight; });
      }
      const card = askCard();
      if (card) col.prepend(card);
      page.replaceChildren(sidebar("ai", chatId), col);
    };
    draw = redraw;
    redraw();
    pollAsks();
    Promise.all([loadState(), loadChats(), chatId ? openChat(chatId).catch(fail) : null])
      .then(() => { if (draw === redraw) redraw(); }).catch(fail);
    return page;
  },
  leave() { draw = null; clearInterval(askTimer); askTimer = null; },
};

function removeChat(id) {
  confirmPopup({ title: "Delete this chat?", text: "It is gone from every device and box.", yes: "Delete", onyes: async () => {
    try {
      await ask({ do: "delete", chat: id });
      opened.delete(id);
      chats = (chats ?? []).filter((c) => c.id !== id);
      go("ai", {});
    } catch (e) { fail(e); throw e; }
  } });
}

// Connectors: the member's Commonty services, and where each one's data may go
const SERVICE = { files: "Files", mail: "Mail", calendar: "Calendar", photos: "Photos", contacts: "Contacts", git: "Git", movies: "Movies" };
const WHERE = [
  ["devices", "Your devices only", { devices: true, boxes: false, community: false, providers: false }],
  ["boxes", "Your devices and boxes", { devices: true, boxes: true, community: false, providers: false }],
  ["commonty", "Anywhere in Commonty", { devices: true, boxes: true, community: true, providers: false }],
  ["anywhere", "Anywhere, provider keys too", { devices: true, boxes: true, community: true, providers: true }],
];
const whereOf = (r) => (WHERE.find(([, , w]) => w.devices === r.devices && w.boxes === r.boxes && w.community === r.community && w.providers === r.providers) ?? WHERE[1])[0];

export const aiConnectors = {
  frame: "app",
  service: "AI",
  search: false,
  render() {
    const page = el("div", { className: "ai-page" });
    const redraw = () => {
      const s = state?.settings ?? { services: {} };
      // the library lists only connectors that work; the page keeps no list of its own
      const listed = (state?.library ?? []).filter((e) => e.kind === "commonty").map((e) => [e.id, SERVICE[e.id] ?? e.name, e.reaches.join(", ")]);
      const rows = listed.map(([key, name, reaches]) => {
        const r = { on: false, devices: true, boxes: true, community: false, providers: false, ...(s.services?.[key] ?? {}) };
        const save = (routes) => {
          s.services = { ...(s.services ?? {}), [key]: routes };
          redraw();
          ask({ do: "set", service: key, routes }).then((x) => { state.settings = x.settings; }).catch(fail);
        };
        const t = el("c-toggle", { label: name, checked: r.on });
        t.addEventListener("change", (e) => save({ ...r, on: e.detail }));
        const sel = el("select", { className: "ai-pick", ariaLabel: `Where ${name} may go`, disabled: !r.on,
          onchange: () => save({ on: r.on, ...WHERE.find(([k]) => k === sel.value)[2] }) }, ...WHERE.map(([k, label]) => el("option", { value: k, text: label })));
        sel.value = whereOf(r);
        return el("div", { className: "ai-conn" }, el("span", { className: "ai-conn-tile", text: name[0] }),
          el("span", { className: "ai-conn-name", title: reaches }, name), sel, t);
      });
      page.replaceChildren(sidebar("connectors", null),
        el("main", { className: "ai-main" }, el("div", { className: "ai-column" },
          el("h1", { className: "ai-title", text: "Connectors" }),
          el("h2", { className: "ai-sub", text: "Commonty" }),
          el("div", { className: "ai-card" }, ...rows))));
    };
    draw = redraw;
    redraw();
    Promise.all([state ? null : loadState(), chats ? null : loadChats()]).then(() => { if (draw === redraw) redraw(); }).catch(fail);
    return page;
  },
  leave() { draw = null; },
};

export const screens = { ai, aiConnectors, aiVoice };

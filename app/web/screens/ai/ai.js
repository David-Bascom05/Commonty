// AI (docs/design/ai.md, Chat): the chats beside a reading column and the
// composer; a provider key to add where there is nothing to answer yet. Answers stream in as the app tells
// them. Drawn at once from what was last read, read again behind. Answers
// are text: no remote picture is ever loaded and links are shown with
// their whole address, never followed from here
"use strict";

import { el } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import { pickSpace } from "../../space.js";
import { go, fail, toast, status } from "../../app.js";
import { LANGUAGES, languageOf, colour } from "../../shared/editor/code.js";
import { APPS, CHATGPT, MOST_FILE, mayGo, ai, answerers, asked, ask, canAnswer, dataOf, draft, dropDraft, fileChip, loadChats, looks, pictureOf, loadProject, loadShares, loadState, modelName, newTo, openChat, pinOf, readyBox, readyModel, valueOf, words, sendNow, forgetSession as forget, keyName } from "./state.js";
import { hush, pieces, read, reads, voices } from "../../shared/aloud/aloud.js";
import { systemVoice } from "./voice.js";
import { talkButton } from "../dictation/talk.js";
import { aiSettings, chatgptUnknown, start } from "./settings.js";
import { openBeside, titled, worth, worthCode } from "./beside.js";
import { remembered, writeLine } from "./memory.js";
import { canShare, refusedShares, shareChat } from "./share.js";
import { givenOf, nameOf, nameProject, projectPage } from "./project.js";

const PLACE = { device: "This device", helpers: "Your", own: "Your box", family: "Family box", community: "Community box" };

// the faint line under an answer: where it ran, and what is not proven
export function provenanceLine(p) {
  if (!p) return "";
  const place = p.route === "provider" ? `${p.name} · your ${p.name === "ChatGPT" ? "plan" : "key"}` : p.route === "community" ? PLACE.community : `${PLACE[p.route] ?? ""} ${p.name}`.trim();
  const model = p.model ? modelName(p.model.id) : p.providerModel ?? "";
  const bits = [place, model];
  if (p.proof === "promised") bits.push("signed image, not proven");
  if (p.leftOut?.length) bits.push(`${p.leftOut.map((s) => APPS[s]?.name ?? s).join(", ")} left out: not allowed there`);
  return bits.filter(Boolean).join(" · ");
}

// links shown as their words and whole address, never followed. Only a page the
// answer's own search found is one to press: the model's words cannot add any
const plainLinks = (s, sources = []) => s.replace(/!?\[([^\]]*)\]\(([^)\s]+)[^)]*\)/g, (all, t, u) => (all[0] !== "!" && sources.some((x) => x.url === u) ? all : `${t} (${u})`));
const site = (url) => { try { return new URL(url).hostname.replace(/^www\./, ""); } catch { return url; } };
const visit = (of, url) => ask({ do: "openSource", chat: of.chat, id: of.id, url }).catch(fail);
const cite = (of, url, kids) => el("a", { className: "ai-cite", href: url, title: url, onclick: (e) => { e.preventDefault(); visit(of, url); } }, ...kids);
// the pages an answer cites, by their numbers
function sourcesOf(of) {
  const all = of.sources ?? [], FEW = 5;
  if (!all.length) return null;
  const one = (s, i) => el("c-button", { label: `${i + 1} · ${site(s.url)}`, variant: "secondary", size: "tiny", title: `${s.title ? `${s.title}\n` : ""}${s.url}`, onclick: () => visit(of, s.url) });
  const row = el("div", { className: "ai-sources", role: "group", ariaLabel: "Sources" }, ...all.slice(0, FEW).map(one));
  if (all.length > FEW) row.append(el("c-button", { label: `${all.length - FEW} more`, variant: "quiet", size: "tiny", onclick: () => row.replaceChildren(...all.map(one)) }));
  return row;
}
const short = (title) => (title.length > 32 ? `${title.slice(0, 31).trimEnd()}…` : title);
// the earlier answers that did not go with a question, by the apps they were made from
function withoutOf(of) {
  if (!of.without) return null;
  const apps = of.without.apps.map((a) => APPS[a]?.name ?? a).join(", ");
  return el("p", { className: "ai-none ai-without", text: `Earlier answers made from your ${apps} are left out: ${of.without.search ? "never sent with a web search" : "not allowed there"}` });
}
// the person's own things an answer was given, each opened by its app
function thingsOf(of) {
  if (!of.things) return null;
  if (!of.things.length) return el("p", { className: "ai-none", text: "Nothing found in your own things" });
  const open = async (t) => { await pickSpace(null); go(...APPS[t.service].open(t.item)); };
  return el("div", { className: "ai-sources", role: "group", ariaLabel: "Used for this answer" }, ...of.things.filter((t) => APPS[t.service]).map((t) =>
    el("c-button", { label: short(t.title) || APPS[t.service].none, icon: APPS[t.service].icon, variant: "secondary", size: "tiny", title: `${APPS[t.service].name}: ${t.title || APPS[t.service].none}`, onclick: () => open(t).catch(fail) })));
}
// the projects whose instructions or files it was given
const projectsOf = (of) => (of.projects ?? []).map((p) => (nameOf(p.id)
  ? el("div", { className: "ai-sources ai-given" }, el("span", { text: `Used ${givenOf(p, "")}` }), el("c-button", { label: short(p.name), icon: "folder", variant: "secondary", size: "tiny", title: p.name, onclick: () => go("ai", { project: p.id }) }))
  : el("p", { className: "ai-none", text: `Used ${givenOf(p)}` })));
const nameOfChat = (id) => ai.opened.get(id)?.meta?.title;
const copies = async (text) => { try { await navigator.clipboard.writeText(text); toast("Copied"); } catch { fail("Could not copy"); } };
// its colours lie over it once it is on the page
const coloured = (pre, known) => { if (known) requestAnimationFrame(() => { if (pre.isConnected) colour(pre, known); }); return pre; };
const body = (text, of = {}) => {
  const link = (url) => ((of.sources ?? []).some((s) => s.url === url) ? { make: (kids) => cite(of, url, kids) } : null);
  const langs = new Map();
  const all = el("div", { className: "ai-text md" }, markdown(plainLinks(text, of.sources), { link, code: (pre, lang) => langs.set(pre, lang) }));
  for (const pre of all.querySelectorAll("pre")) {
    const box = el("div", { className: "ai-code" });
    pre.replaceWith(box);
    const code = pre.textContent, known = languageOf(langs.get(pre));
    // once it is all there: coloured, and named
    if (of.role) coloured(pre, known);
    const wide = of.role && worthCode(code) ? el("c-iconbutton", { icon: "full", label: "Open beside", size: "small", className: "ai-wide", onclick: () => openBeside(wide.closest(".ai-page"), { title: titled("", nameOfChat(of.chat)), text: code, lang: langs.get(pre) ?? "", draw: () => coloured(el("pre", {}, el("code", { text: code })), known) }, wide) }) : null;
    box.append(el("div", { className: "ai-code-head" }, el("span", { text: LANGUAGES[known]?.label ?? langs.get(pre) ?? "" }), ...(wide ? [wide] : []), el("c-iconbutton", { icon: "copy", label: "Copy code", size: "small", onclick: () => copies(code) })), pre);
  }
  return all;
};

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

// how much of a long text this device's model has read
const reading = (far) => el("c-meter", { percent: Math.round(far * 100), text: `${Math.round(far * 100)}%`, note: "read" });
const keyOf = (id) => (ai.state?.keys ?? []).find((k) => k.id === id);
const providerOf = (id) => ai.state?.providers.find((p) => p.id === keyOf(id)?.provider);
// whom an answer is waited for: a provider by its name, the person's own server by the key's
const whom = (pin) => { const p = providerOf(pin?.provider); return pin?.provider === CHATGPT ? "ChatGPT" : p?.custom ? keyOf(pin.provider).name : p?.name; };
// until the first word: who is waited for, how long already, and whether it thinks
function waiting(live) {
  if (!live.whom && !live.looking) return el("div", { className: "ai-wait", role: "status", ariaLabel: "Writing" });
  const secs = el("span", { className: "ai-secs", ariaHidden: "true" });
  const tick = () => { secs.textContent = `${Math.max(0, Math.floor((Date.now() - live.since) / 1000))} s`; };
  tick();
  const timer = setInterval(() => (secs.isConnected ? tick() : clearInterval(timer)), 1000);
  return el("div", { className: "ai-waits" }, el("div", { className: "ai-wait" }), el("span", { role: "status", text: live.looking ? "Looking through your things" : live.searching ? "Searching the web" : live.thinking ? "Thinking" : `Waiting for ${live.whom}` }), secs);
}
const answered = (live) => el("div", {}, withoutOf(live), live.text ? el("div", {}, body(live.text, live), live.searching ? waiting(live) : null) : live.far ? reading(live.far) : waiting(live));

const writing = (chatId) => [...ai.live.values()].find((l) => chatId && l.chat === chatId) ?? null;

// Where the next answer runs: the person's box, this device's model, or a key and its model.
// The chat's own, else what the person last picked here, else the first
let picked = null;
function picker(meta, changed) {
  const sel = el("c-select", { className: "ai-pick", label: "Model", bare: true, size: "small", options: [] });
  const value = valueOf;
  const pin = () => pinOf(sel.value);
  let mine = meta?.pin ?? picked;
  sel.onchange = () => { mine = picked = pin(); changed(pin()); };
  let made = "";
  const fill = async () => {
    const chatgpt = ai.state?.chatgpt.signedIn;
    const opts = await answerers(fail);
    // a chat of ChatGPT's stays its own: nothing the person pays for otherwise takes its place unasked
    if (mine?.provider === CHATGPT && !opts.some((o) => o.value === value(mine))) opts.push({ value: value(mine), label: `${mine.model} · ChatGPT${chatgpt ? "" : ", signed out"}` });
    sel.update({ options: opts, value: mine && opts.some((o) => o.value === value(mine)) ? value(mine) : opts[0]?.value ?? "" });
    changed(pin());
  };
  // filled again when a model or a key came or went
  const refresh = () => {
    const now = JSON.stringify([readyModel()?.id, readyBox()?.model.id, (ai.state?.keys ?? []).map(keyName), ai.state?.chatgpt.signedIn && ai.state.chatgpt.email]);
    if (now !== made) { made = now; fill(); }
  };
  return { el: sel, pin, refresh };
}

// how much of files a model on the person's own hardware reads whole, in characters
const HERE_READS = 16_000;
// (as app/ai/src/lib.rs has it)
const MOST_PICTURES = 20;

// The composer, made once for a page: an answer that comes meanwhile never
// takes what is being typed. `project`: the one a new chat is begun in
function composer(chatId, meta, project = null) {
  const kept = draft(chatId);
  let images = [], files = [];
  const box = el("textarea", { rows: 1, placeholder: "Message", ariaLabel: "Message", autofocus: true }); // grows with what is typed, in the composer's own frame
  const grow = () => { box.style.height = "auto"; box.style.height = `${Math.min(box.scrollHeight, 260)}px`; };
  const refused = el("div", { className: "ai-refused" });
  kept.said = () => refused.replaceChildren(...(kept.refused ? [el("c-notice", { tone: "warn", text: `Not saved: ${kept.refused}` })] : []));
  kept.read().then((text) => { if (!box.value && text) { box.value = text; grow(); canSend(); ahead(); } kept.said(); }).catch(fail);
  const attached = el("div", { className: "ai-attached" });
  const fileIn = el("input", { type: "file", multiple: true, hidden: true }); // the system's file chooser, never shown
  // a PDF, a text or a table is read on this device and only its words go; a picture goes itself, and so do the
  // pages of a PDF that has no words
  const wait = new Set(), order = []; // in the order they were given, whichever was read first
  const add = async (f) => {
    const picture = f.type.startsWith("image/") && f.type !== "image/svg+xml", can = looks(where.pin());
    if (picture && !can) { fail(where.pin().provider === CHATGPT ? "ChatGPT takes no pictures from apps" : "This model reads text only"); return; }
    if (f.size > MOST_FILE) { fail(`${f.name} is larger than 32 MB`); return; }
    const mine = { name: f.name };
    const off = () => { wait.delete(mine); files = files.filter((x) => x !== mine); images = images.filter((x) => x.of !== mine); node.remove(); changed(); };
    const changed = () => { canSend(); goes(); ahead(); };
    let node = fileChip(mine, off);
    node.classList.add("busy");
    attached.append(node);
    wait.add(mine);
    order.push(mine);
    canSend();
    try {
      const got = picture ? await pictureOf(f) : await ask({ do: "readFile", name: f.name, data: await dataOf(f), pictures: can });
      if (!wait.has(mine)) return;
      const pages = picture ? [got] : got.pages?.map((data) => ({ mime: "image/jpeg", data }));
      if (images.length + (pages?.length ?? 0) > MOST_PICTURES) throw new Error(`At most ${MOST_PICTURES} pictures in a message`);
      if (pages) images = [...images, ...pages.map((p) => ({ ...p, of: mine }))].sort((a, b) => order.indexOf(a.of) - order.indexOf(b.of));
      else { files = [...files, Object.assign(mine, got)]; read.refused = null; }
      if (picture) {
        const thumb = el("span", { className: "ai-thumb" }, el("img", { alt: f.name, src: `data:${got.mime};base64,${got.data}` }), el("c-iconbutton", { icon: "x", label: `Remove ${f.name}`, size: "small", onclick: off }));
        node.replaceWith(thumb);
        node = thumb;
      } else if (pages || got.cut) node.append(el("span", { className: "ai-cut", text: !pages ? "only its start" : got.of > pages.length ? `its first ${pages.length} pages, as pictures` : "as pictures" }));
    } catch (e) { node.remove(); fail(e); } finally { wait.delete(mine); node.classList.remove("busy"); changed(); }
  };
  // files dropped on the window: the app has them and gives them one by one
  const KIND = { png: "png", jpg: "jpeg", jpeg: "jpeg", webp: "webp", gif: "gif", bmp: "bmp", avif: "avif" };
  const dropped = async () => {
    try {
      for (let f; (f = await ask({ do: "dropped" })) && wrap.isConnected;) {
        if (f.error) { fail(`${f.name}: ${f.error}`); continue; }
        const kind = KIND[f.name.split(".").at(-1).toLowerCase()];
        await add(new File([Uint8Array.from(atob(f.data), (c) => c.charCodeAt(0))], f.name, { type: kind ? `image/${kind}` : "" }));
      }
      if (wrap.isConnected) box.focus();
    } catch (e) { fail(e); }
  };
  fileIn.onchange = () => { [...fileIn.files].forEach(add); fileIn.value = ""; };
  // a picture copied elsewhere, a screenshot say
  box.addEventListener("paste", (e) => { const all = [...(e.clipboardData?.files ?? [])]; if (all.length && !e.clipboardData.getData("text/plain")) { e.preventDefault(); all.forEach(add); } });
  // said before anything is sent: what of this goes to whom
  const to = el("div", { className: "ai-none ai-goes", role: "status", hidden: true });
  const goes = () => {
    const pin = where.pin(), name = whom(pin), c = ai.opened.get(chatId), before = c ? path(c) : [];
    const some = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`, both = (all) => all.filter(Boolean).join(" and ");
    const pictures = (all) => all.reduce((n, r) => n + (r.parts ?? []).filter((p) => p.type === "image").length, 0), had = pictures(before);
    // who answered since has what was given before, and so has who answers now. (All servers of the person's own are named alike there)
    const fresh = providerOf(pin.provider)?.custom ? before : writing(chatId)?.whom === name ? [] : newTo(name, before);
    const seen = pictures(fresh), told = fresh.reduce((n, r) => n + (r.files ?? []).length, 0);
    const now = name ? both([images.length && some(images.length, "picture"), files.length && `the words of ${some(files.length, "file")}`]) : "";
    const then = name ? both([looks(pin) && seen && some(seen, "earlier picture"), told && `the words of ${some(told, "earlier file")}`]) : "";
    const text = both([now, then]) ? `Goes to ${name}, now and with later questions: ${both([now, then])}` : "";
    const blind = (images.length || had) && !looks(pin) ? images.length ? "This model takes no pictures. Pick another, or remove them" : "This model can't see the pictures in this chat" : "";
    to.textContent = [text, blind].filter(Boolean).join(". ");
    to.hidden = !to.textContent;
  };
  const attach = el("c-iconbutton", { icon: "plus", label: "Attach a file", className: "ai-attach", onclick: () => fileIn.click() });
  const act = el("c-iconbutton", { className: "ai-send", variant: "primary" });
  const plan = el("div", { className: "ai-plan", hidden: true }, el("span", { text: "Using ChatGPT plan" }));
  const pace = el("c-select", { className: "ai-pick ai-pace", label: "Thinking", bare: true, size: "small", hidden: true,
    options: [{ value: "quick", label: "Quick" }, { value: "thorough", label: "Thorough" }], value: meta?.thorough ? "thorough" : "quick" });
  // each search is paid with the person's key: off until pressed, and then the chat's
  const seek = el("c-iconbutton", { icon: "globe", label: "Search the web, paid with your key", className: "ai-seek", hidden: true, pressed: Boolean(meta?.search), onclick: () => { seek.pressed = !seek.pressed; if (seek.pressed) things.pressed = false; } });
  // what it finds goes to who answers: off until pressed too. Never both, so that nothing a mail says gets into a search
  const things = el("c-iconbutton", { icon: "folder", label: "Look in your own things", className: "ai-seek ai-things", hidden: true, pressed: Boolean(meta?.things), onclick: () => { things.pressed = !things.pressed; if (things.pressed) { seek.pressed = false; stopAhead(); } } });
  const elsewhere = () => { const p = where.pin(); return Boolean(p.provider || p.routes); };
  const memory = remembered(Boolean(meta?.noMemory), () => ahead());
  const bar = el("div", { className: "ai-bar" });
  const where = picker(meta, (pin) => { plan.hidden = pin.provider !== CHATGPT; pace.hidden = !providerOf(pin.provider)?.levels; seek.hidden = !providerOf(pin.provider)?.search; 
    memory.draw(Boolean(pin.provider));
    const may = asked(Boolean(pin.provider));
    things.hidden = !may.length;
    things.label = `Look in your own things: ${may.map((a) => APPS[a].name).join(", ")}`;
    bar.classList.toggle("seeks", !seek.hidden || !things.hidden); goes(); ahead(); });
  // A long text is read by this device's model as soon as it is there, not only once it is sent
  const LONG = 800;
  const read = { text: "", files: [], parent: null, refused: null, done: false, timer: 0 };
  const far = el("div", { className: "ai-reading", hidden: true });
  const showFar = (of) => {
    far.hidden = of === null;
    if (of !== null) far.replaceChildren(reading(of), el("c-button", { label: "Cancel", variant: "quiet", size: "small", onclick: () => { read.refused = read.text; stopAhead(); } }));
  };
  const same = () => read.files.length === files.length && files.every((f, i) => f === read.files[i]);
  const reads = () => Boolean(read.text || read.files.length);
  const stopAhead = () => {
    if (!reads()) return;
    Object.assign(read, { text: "", files: [] });
    showFar(null);
    ask({ do: "readStop" }).catch(fail);
  };
  const parentNow = () => (chatId ? ai.opened.get(chatId)?.leaf : null) ?? null;
  const ahead = () => {
    clearTimeout(read.timer);
    // changed while it is read: that ends at once, and what is there after a pause is read on from what stayed the same
    if (reads() && !read.done && (box.value !== read.text || !same())) stopAhead();
    read.timer = setTimeout(async () => {
      const [text, parent, given] = [box.value, parentNow(), files];
      const long = text.length + given.reduce((n, f) => n + f.text.length, 0);
      if (!box.isConnected || writing(chatId)) return;
      if (read.refused !== null && !text.startsWith(read.refused)) read.refused = null;
      const goesOn = reads() && same() && text.startsWith(read.text) && parent === read.parent;
      // of a file too long for it, the parts that fit the question are read: once it is sent
      const inside = ai.opened.get(chatId)?.meta.folder || project, shared = inside && nameOf(inside) ? ai.project.get(inside)?.files : [];
      const whole = shared && given.reduce((n, f) => n + f.text.length, 0) + shared.reduce((n, f) => n + f.chars, 0) <= HERE_READS;
      if (long < LONG || !whole || elsewhere() || (things.pressed && !things.hidden) || !readyModel() || read.refused !== null) { if (!goesOn || elsewhere()) stopAhead(); return; }
      if (goesOn && text.length - read.text.length < LONG) return;
      Object.assign(read, { text, parent, files: given, done: false });
      try {
        await kept.read();
        // changed, sent or left meanwhile
        if (read.text !== text || read.files !== given || !box.isConnected) return;
        await ask({ do: "read", chat: chatId ?? kept.chat, project, memory: memory.lines(), parent, text, files: given });
      } catch { showFar(null); } // sent, it is read all the same
    }, 500);
  };
  const empty = () => Boolean(wait.size) || (!box.value.trim() && !images.length && !files.length);
  const canSend = () => { if (!writing(chatId)) act.disabled = empty(); };
  // what was typed; an answer to be given again; or an earlier message with other words, and what was typed stays
  const send = async ({ again = null, edited = null } = {}) => {
    if (writing(chatId) || (!again && !edited && empty())) return;
    const text = again ? "" : edited ? edited.text : box.value;
    const sent = again ? [] : edited ? edited.images : images, given = again ? [] : (edited ?? { files }).files;
    const parent = (again ?? edited)?.parent ?? (again || edited ? null : parentNow());
    const since = Date.now();
    const pin = where.pin(), sentLines = memory.lines();
    act.disabled = true;
    try {
      await kept.read();
      await kept.save();
      const r = await ask({ do: "send", ago: Date.now() - since, thorough: pace.value === "thorough", search: Boolean(seek.pressed && !seek.hidden), things: Boolean(things.pressed && !things.hidden), chat: chatId ?? kept.chat, project, memory: sentLines, parent, text, images: sent.map(({ mime, data }) => ({ mime, data })), files: given, regenerate: Boolean(again), pin });
      if (!again && !edited) {
        kept.sent();
        box.value = "";
        Object.assign(read, { text: "", files: [], refused: null });
        showFar(null);
        images = [];
        files = [];
        attached.replaceChildren();
        goes();
        grow();
      } else if (box.value) {
        // the app lets a chat's draft go with any message: what is still typed here is kept again
        kept.on = null;
        kept.type(box.value);
      }
      let oc = ai.opened.get(r.chat);
      if (!oc) { oc = { meta: r.meta, records: new Map(), leaf: null }; ai.opened.set(r.chat, oc); }
      oc.meta = r.meta;
      // seen now
      for (const l of ai.state.memory ?? []) if (sentLines?.some((s) => s.id === l.id && s.text === l.text)) l.shown = true;
      if (!again) oc.records.set(r.question, { id: r.question, parent, role: "user", parts: [{ type: "text", text }, ...sent.map(({ mime, data }) => ({ type: "image", mime, data }))], files: given, at: Date.now() / 1000 });
      // a quick answer may be whole already
      if (!oc.records.has(r.answer)) {
        oc.leaf = r.question;
        // its first events may be here before this
        ai.live.set(r.answer, { chat: r.chat, id: r.answer, text: "", ...ai.live.get(r.answer), whom: whom(pin), since });
      }
      ai.chats = [{ id: r.chat, title: r.meta.title, folder: r.meta.folder, at: r.meta.at }, ...(ai.chats ?? []).filter((x) => x.id !== r.chat)];
      if (chatId !== r.chat) go("ai", { chat: r.chat });
      else ai.draw?.();
      return true;
    } catch (e) { fail(e); return false; } finally { act.disabled = false; canSend(); }
  };
  box.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); send(); }
    // Escape ends the answer being written, as the button does
    const w = e.key === "Escape" && !e.isComposing && writing(chatId);
    if (w) { e.preventDefault(); ask({ do: "stop", id: w.id }).catch(fail); }
  });
  box.addEventListener("input", () => { grow(); kept.type(box.value); canSend(); ahead(); });
  const wrap = el("div", { className: "ai-composer" }, attached, box, far, bar, fileIn);
  bar.append(attach, seek, things, where.el, pace, el("span", { className: "ai-break" }), el("span", { className: "grow" }), talkButton(box, { leads: true }), act);
  const button = () => {
    where.refresh();
    memory.draw();
    goes();
    ahead();
    const w = writing(chatId);
    // made again only when it changes: it keeps its focus
    if (act.label !== (w ? "Stop" : "Send")) act.update({ label: w ? "Stop" : "Send", icon: w ? "stop" : "up" });
    if (w) act.disabled = false;
    canSend();
    act.onclick = w ? () => ask({ do: "stop", id: w.id }).catch(fail) : () => send();
  };
  button();
  return {
    el: el("div", { className: "ai-foot-bar" }, refused, plan, memory.el, to, wrap),
    button, send, dropped,
    over(on) { wrap.classList.toggle("over", on); },
    far(of) {
      if (of.chat !== (chatId ?? kept.chat) || !read.text) return;
      read.done = of.far === null;
      showFar(of.far);
    },
    // the page is left: what is typed is kept, and read on from there when it is back
    leave() { clearTimeout(read.timer); if (!read.done) stopAhead(); },
  };
}

// an earlier message, changed where it stands
function editor(r, comp, close) {
  const box = el("textarea", { ariaLabel: "Edit message", rows: 1, value: words(r) }); // grows with its words, in the message's own frame
  const grow = () => { box.style.height = "auto"; box.style.height = `${Math.min(box.scrollHeight, 400)}px`; };
  const images = (r.parts ?? []).filter((p) => p.type === "image").map(({ mime, data }) => ({ mime, data })), files = r.files ?? [];
  const send = async () => { if ((box.value.trim() || files.length || images.length) && await comp.send({ edited: { parent: r.parent ?? null, text: box.value, images, files } })) close(); };
  box.addEventListener("input", grow);
  box.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); send(); }
    if (e.key === "Escape") { e.preventDefault(); close(); }
  });
  const node = el("div", { className: "ai-you ai-editing" }, box, el("div", { className: "ai-edit-foot" },
    el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: close }), el("c-button", { label: "Send", size: "small", onclick: send })));
  return { id: r.id, node, focus() { grow(); box.focus(); } };
}

// reads an answer aloud, and stops; there only where this computer has a voice of its own
function aloud(id, text) {
  const none = (lang) => fail(lang ? `This computer has no voice of its own for ${new Intl.DisplayNames(["en"], { type: "language" }).of(lang)}` : "This computer's voice stopped");
  systemVoice();
  const b = el("c-iconbutton", { className: "ai-aloud", size: "small", onclick: () => (reads(id) ? hush() : read(id, pieces(text), none)) });
  b.paint = () => {
    const held = b.contains(document.activeElement);
    b.hidden = !voices().length;
    b.update({ icon: reads(id) ? "stop" : "sound", label: reads(id) ? "Stop reading" : "Read aloud, with this computer's own voice" });
    if (held) b.focus();
  };
  b.paint();
  return b;
}
window.addEventListener("commonty-aloud", () => { for (const b of document.querySelectorAll(".ai-aloud")) b.paint(); });

function message(chat, c, r, comp, redraw, edit) {
  if (r.role === "user") {
    if (edit.now?.id === r.id) return edit.now.node;
    const pics = (r.parts ?? []).filter((p) => p.type === "image").map((p) => el("img", { className: "ai-pic", alt: "Attached picture", src: `data:${p.mime};base64,${p.data}` }));
    const given = r.files ?? [];
    // (as core/ai/core/src/files.rs has it)
    const parts = !c.meta.pin?.provider && given.reduce((n, f) => n + f.text.length, 0) > HERE_READS;
    return el("div", { className: "ai-you" }, given.length ? el("div", { className: "ai-files" }, ...given.map((f) => fileChip(f)), parts ? el("span", { className: "ai-cut", text: "Only the parts that fit your question are read" }) : null) : null, pics.length ? el("div", { className: "ai-pics" }, ...pics) : null, words(r),
      el("c-iconbutton", { className: "ai-edit", icon: "pen", label: "Edit", size: "small", onclick: () => {
        edit.now = editor(r, comp, () => { edit.now = null; redraw(); });
        redraw();
        edit.now.focus();
      } }),
      words(r).trim() ? el("c-iconbutton", { className: "ai-edit ai-copy", icon: "copy", label: "Copy", size: "small", onclick: () => copies(words(r)) }) : null,
      mayGo("memory") !== "off" && words(r).trim() ? el("c-iconbutton", { className: "ai-edit ai-keep", icon: "star", label: "Remember this", size: "small", onclick: () => writeLine({ text: words(r) }) }) : null);
  }
  const sib = siblings(c, r);
  const at = sib.findIndex((x) => x.id === r.id);
  const wide = worth(words(r)) ? el("c-iconbutton", { icon: "full", label: "Open beside", size: "small", className: "ai-wide", onclick: () => openBeside(wide.closest(".ai-page"), { title: titled(words(r), c.meta.title), text: words(r), lang: null, draw: () => body(words(r), { sources: r.sources, chat }) }, wide) }) : null;
  const text = words(r) ? body(words(r), { ...r, chat }) : null;
  return el("div", { className: "ai-answer" },
    withoutOf(r),
    text,
    sourcesOf({ ...r, chat }),
    thingsOf(r),
    ...projectsOf(r),
    r.error ? ai.state?.chatgpt.unknown?.line === r.error ? chatgptUnknown() : el("div", { className: "ai-failed" }, el("c-notice", { tone: "warn", text: r.error }),
      el("c-button", { label: "Try again", variant: "secondary", size: "small", onclick: () => comp.send({ again: r }) })) : null,
    el("div", { className: "ai-foot" },
      sib.length > 1 ? el("span", { className: "ai-branch" },
        el("c-iconbutton", { icon: "back", label: "Previous answer", size: "small", disabled: at === 0, onclick: () => { if (at > 0) { c.leaf = leafUnder(c, sib[at - 1].id); redraw(); } } }),
        `${at + 1}/${sib.length}`,
        el("c-iconbutton", { className: "ai-next", icon: "back", label: "Next answer", size: "small", disabled: at === sib.length - 1, onclick: () => { if (sib[at + 1]) { c.leaf = leafUnder(c, sib[at + 1].id); redraw(); } } })) : null,
      el("c-iconbutton", { icon: "copy", label: "Copy", size: "small", onclick: () => copies(words(r)) }),
      text ? aloud(r.id, text) : null,
      el("c-iconbutton", { icon: "again", label: "Answer again", size: "small", onclick: () => comp.send({ again: r }) }),
      wide,
      r.provenance ? el("span", { className: "ai-where", text: provenanceLine(r.provenance) }) : null));
}

// the chats by when they were last used, the newest first
function byDay(chats) {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  const since = [["Today", 0], ["Yesterday", 1], ["Previous 7 days", 7], ["Older", Infinity]];
  const groups = since.map(([label, days]) => ({ label, from: day.getTime() / 1000 - days * 86400, chats: [] }));
  for (const c of chats) groups.find((g) => c.at >= g.from).chats.push(c);
  return groups.filter((g) => g.chats.length);
}

const chatTabs = (chats) => chats.map((c) => ({ key: c.id, label: c.title || "New chat" }));

// on a phone the list is put away, and opened over the page
let open = false;
// the chats are looked for by their titles: what is typed stays while the page is drawn again
let find = null;
// beside every page of AI's: New chat, the projects, the chats, Settings
export function sidebar(here, current, project = null) {
  const nav = (tabs, active, label, to) => {
    const n = el("c-sidenav", { tabs, active, label });
    n.addEventListener("change", (e) => { open = false; to(e.detail); });
    return n;
  };
  const chats = ai.chats ?? [];
  find ??= el("c-search", { className: "ai-find", label: "Search titles", size: "small" });
  const recents = el("div", { className: "ai-recents" });
  const list = () => {
    const q = (find.value ?? "").trim().toLowerCase(), hit = chats.filter((c) => (c.title || "New chat").toLowerCase().includes(q));
    recents.replaceChildren(...byDay(hit).flatMap((g) => [el("h2", { text: g.label }), nav(chatTabs(g.chats), current ?? "", `Chats, ${g.label}`, (id) => { find.value = ""; go("ai", { chat: id }); })]),
      ...(q && !hit.length ? [el("p", { className: "ai-none", text: "No chat has this in its title" })] : []));
  };
  find.oninput = list;
  if (!chats.length) find.value = "";
  list();
  const show = el("c-iconbutton", { icon: open ? "x" : "menu", label: open ? "Close" : "Chats", onclick: () => {
    open = !open;
    side.classList.toggle("open", open);
    show.update({ icon: open ? "x" : "menu", label: open ? "Close" : "Chats" });
  } });
  const side = el("aside", { className: `ai-side${open ? " open" : ""}` },
    el("div", { className: "ai-top" }, show, el("span", { className: "grow" }), el("c-iconbutton", { icon: "plus", label: "New chat", onclick: () => go("ai") })),
    nav([{ key: "new", label: "New chat", icon: "plus" }, ...(canAnswer() ? [{ key: "project", label: "New project", icon: "folder" }] : [])], here === "ai" && !current && !project ? "new" : "", "AI", (to) => { if (to === "new") { go("ai"); return; } ai.draw?.(); nameProject(); }),
    ai.projects.length ? el("div", { className: "ai-projects" }, el("h2", { text: "Projects" }), nav(ai.projects.map((p) => ({ key: p.id, label: p.name })), project ?? "", "Projects", (id) => go("ai", { project: id }))) : null,
    chats.length ? find : null, recents,
    nav([{ key: "settings", label: "Settings", icon: "gear" }], here === "settings" ? "settings" : "", "AI's settings", () => go("aiSettings")));
  return side;
}

window.addEventListener("commonty-drop", (e) => ai.drop?.(e.detail));

const aiScreen = {
  frame: "app",
  service: "AI",
  search: false,
  render(p) {
    open = false;
    const chatId = p.chat ?? null;
    const projectId = chatId ? null : p.project ?? null;
    let inside = null;
    const page = el("div", { className: "ai-page" });
    let comp = null;
    let shown = "";
    let thread = null;
    let scroller = null;
    let down = null;
    const edit = { now: null };
    const atEnd = () => scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 60;
    const toEnd = () => { scroller.scrollTop = scroller.scrollHeight; };
    const main = el("main", { className: "ai-main" });
    const redraw = (what, live) => {
      // a word: only the answer it belongs to, and the page follows it if it was at its end
      if (what === "words") {
        const node = thread?.querySelector(`[data-live="${live.id}"]`);
        if (node) {
          const end = atEnd();
          node.replaceChildren(answered(live));
          if (end) toEnd();
          down.hidden = atEnd();
          return;
        }
        if (live.chat !== chatId) return;
      }
      if (what === "reading") { comp?.far(live); return; }
      if (!ai.state) return;
      const now = canAnswer() ? "chat" : "start";
      if (now === "start") {
        if (what === "download" && shown === "start") { main.firstChild?.progress?.(); return; }
        shown = now;
        comp = null;
        page.replaceChildren(sidebar("ai", chatId), main);
        main.className = "ai-main middle";
        main.replaceChildren(start());
        return;
      }
      if (what === "download") return;
      let fresh = false;
      if (shown !== now) {
        shown = now;
        comp = composer(chatId, chatId ? ai.opened.get(chatId)?.meta : null, projectId);
        inside = null;
        thread = el("div", { className: "ai-column" });
        scroller = el("div", { className: "ai-scroll", onscroll: () => { down.hidden = atEnd(); } }, thread);
        down = el("c-iconbutton", { className: "ai-down", icon: "down", label: "To the end", variant: "edge", size: "small", hidden: true, onclick: toEnd });
        comp.el.prepend(down);
        main.className = `ai-main${chatId || projectId ? "" : " middle"}`;
        main.replaceChildren(...(chatId || projectId ? [scroller] : []), comp.el);
        fresh = true;
        if (readyModel()) ask({ do: "warm" }).catch(fail);
      }
      // the page is put together around the composer, which stays where it is: a
      // field taken out and put back loses its focus
      const finding = find?.contains(document.activeElement);
      if (main.parentElement === page) page.querySelector(".ai-side")?.remove();
      else page.replaceChildren(main);
      page.prepend(sidebar("ai", chatId, projectId));
      if (finding) find.focus();
      if (projectId) {
        if (inside) inside.refresh();
        else {
          inside = projectPage(ai.project.get(projectId), (chats) => {
            const n = el("c-sidenav", { tabs: chatTabs(chats), active: "", label: "Chats in this project" });
            n.addEventListener("change", (e) => go("ai", { chat: e.detail }));
            return n;
          });
          thread.replaceChildren(...inside.nodes);
        }
      }
      if (fresh) comp.el.querySelector("textarea").focus();
      const c = chatId ? ai.opened.get(chatId) : null;
      if (c) {
        const w = writing(chatId);
        // one found as the chat was opened
        if (w) w.whom ??= whom(c.meta.pin);
        // what is read stays where it is; a new question is followed
        const end = fresh || atEnd() || (w && !thread.querySelector(`[data-live="${w.id}"]`));
        const typing = edit.now?.node.contains(document.activeElement);
        thread.replaceChildren(
          el("div", { className: "ai-head" }, el("h1", { className: "ai-title", text: c.meta.title ?? "" }),
            ai.projects.length ? projectOf(chatId, c) : null,
            el("c-iconbutton", { icon: "pen", label: "Rename this chat", onclick: () => renameChat(chatId, c) }),
            canShare() && c.leaf ? el("c-iconbutton", { icon: "team", label: "Share a copy", onclick: () => shareChat(chatId, path(c).at(-1).id).catch(fail) }) : null,
            el("c-iconbutton", { icon: "trash", label: "Delete this chat", onclick: () => removeChat(chatId) })),
          ...refusedShares(chatId, c.refused ?? [], ({ meta }) => { c.meta = meta; c.refused = []; ai.draw?.(); }),
          ...path(c).map((r) => message(chatId, c, r, comp, redraw, edit)),
          ...(w ? [el("div", { className: "ai-answer", dataset: { live: w.id } }, answered(w))] : []));
        if (typing) edit.now?.focus();
        if (end) requestAnimationFrame(toEnd);
      }
      comp.button();
    };
    ai.draw = redraw;
    ai.left = () => comp?.leave();
    ai.drop = (what) => { if (what === "dropped") comp?.dropped(); comp?.over(what === true); };
    // the chat's own model is known before its composer is made
    const known = (!chatId || ai.opened.has(chatId)) && (!projectId || ai.project.has(projectId));
    if (known) redraw();
    const shared = async () => { const id = projectId ?? ai.opened.get(chatId)?.meta.folder; if (id && (projectId || nameOf(id))) await loadProject(id); };
    Promise.all([loadState(), Promise.all([loadChats(), chatId ? openChat(chatId) : null]).then(shared)])
      .then(() => { if (ai.draw === redraw) redraw(); }).catch(fail);
    return page;
  },
  // another device's chats came, or a space answered: read again, and what is typed stays
  changed() {
    const { draw } = ai;
    const shown = [...ai.project.keys()].at(-1);
    Promise.all([loadState(), loadChats().then(() => (shown && nameOf(shown) ? loadProject(shown) : null)), ...[...ai.opened.keys()].map(loadShares)]).then(() => { if (ai.draw === draw) draw?.(); }).catch(fail);
  },
  leave() { hush(); ai.told?.save(); ai.left?.(); ai.left = ai.draw = ai.drop = null; sendNow(); },
};

// the project a chat is in: from its next question on
function projectOf(id, c) {
  const sel = el("c-select", { className: "ai-pick", label: "Project", bare: true, size: "small", value: nameOf(c.meta.folder) ? c.meta.folder : "",
    options: [{ value: "", label: "No project" }, ...ai.projects.map((p) => ({ value: p.id, label: p.name }))] });
  sel.addEventListener("change", async () => {
    try {
      c.meta = (await ask({ do: "rename", chat: id, project: sel.value })).meta;
      if (sel.value) await loadProject(sel.value);
      await loadChats();
      ai.draw?.();
    } catch (e) { fail(e); ai.draw?.(); }
  });
  return sel;
}

function renameChat(id, c) {
  const name = el("c-field", { label: "Name", maxlength: 120, value: c.meta.title ?? "" });
  const keep = async () => {
    save.disabled = true;
    try {
      c.meta = (await ask({ do: "rename", chat: id, title: name.value })).meta;
      await loadChats();
      pop.close();
      ai.draw?.();
    } catch (e) { fail(e); save.disabled = false; }
  };
  const save = el("c-button", { label: "Save", size: "small", onclick: keep });
  name.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); if (!save.disabled) keep(); } });
  const pop = popup({ title: "Rename chat", className: "small", body: name,
    foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: () => pop.close() }), save] });
  name.focus();
}

function removeChat(id) {
  confirmPopup({ title: "Delete this chat?", text: "It goes from all your devices as they sync. Your boxes keep it, sealed, for 90 days or more.", yes: "Delete", onyes: async () => {
    try {
      dropDraft(id);
      await ask({ do: "delete", chat: id });
      ai.opened.delete(id);
      ai.chats = (ai.chats ?? []).filter((c) => c.id !== id);
      go("ai");
    } catch (e) { fail(e); throw e; }
  } });
}

export const screens = { ai: aiScreen, aiSettings: aiSettings(sidebar) };
export { sendNow };
export function forgetSession() {
  picked = null;
  forget();
}

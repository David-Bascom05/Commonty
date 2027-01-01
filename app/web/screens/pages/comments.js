// A page's comments: threads in a panel beside the page, each of the page, of one line or of
// chosen words in it, and at a line with open ones a button with how many. The words are
// marked in the page, by a highlight over them: the text itself knows nothing of it
"use strict";

import { el } from "../../kit/dom.js";
import { place } from "../../shared/editor/code.js";
import { namedIn, offers, parts } from "./names.js";
import { near } from "./words.js";

// where the panel lies over the page (pages.css)
const over = matchMedia("(max-width: 1100px)");
const words = (b) => b.text?.trim() || b.title || b.name || "A line without words";

// `who`: writers.js. able(page): a promise of the people who can open it, [{ key, name, me }].
// used(): the emoji chosen last
export function comments({ ask, fail, flush, who: writers, able = async () => [], used = () => [] }) {
  const nameOf = (r) => (r.mine ? "You" : writers.device(r.device)?.name ?? "Someone else");
  let which = "all"; // those shown: all, open, resolved, or { by } a person
  let shown = null; // the panel: { v, el, draw }

  // the words of open threads, marked where they are now
  const lit = globalThis.CSS?.highlights && typeof Highlight === "function" ? new Highlight() : null;
  if (lit) CSS.highlights.set("commented", lit);
  const textOf = (v, id) => v.ed.rowOf(id);
  const now = (v, t) => { const text = t.at && textOf(v, t.block); return text && near(text.textContent, t.stood, t.at[0]); };
  function light(v) {
    lit?.clear();
    if (lit) for (const t of v.threads ?? []) {
      const at = !t.resolved && now(v, t);
      if (!at) continue;
      const text = textOf(v, t.block), nodes = [], walk = document.createTreeWalker(text, NodeFilter.SHOW_TEXT), r = document.createRange();
      while (walk.nextNode()) nodes.push(walk.currentNode);
      r.setStart(...place(nodes, at[0]));
      r.setEnd(...place(nodes, at[1]));
      lit.add(r);
    }
  }
  // written in or before them: asked where they are once the typing rests
  let rests = 0;
  function again(v) {
    clearTimeout(rests);
    if ((v.threads ?? []).some((t) => t.at && !t.resolved)) rests = setTimeout(() => { if (v.title.isConnected) flush().then(() => read(v)).catch(fail); }, 1500);
  }
  // a press on marked words opens their thread
  function pressed(v) {
    const at = getSelection().isCollapsed && v.ed.cursor();
    const t = at && (v.threads ?? []).find((x) => !x.resolved && x.block === at.block && ((w) => w && at.start >= w[0] && at.start <= w[1])(now(v, x)));
    if (t) panel(v, null, t.id);
  }

  // a line painted anew has other letters in the page than those that were marked
  function painted(v) {
    let soon = 0;
    new MutationObserver(() => { if (soon || !(v.threads ?? []).some((t) => t.at && !t.resolved)) return; soon = requestAnimationFrame(() => { soon = 0; if (v.title.isConnected) light(v); }); })
      .observe(v.ed.body, { childList: true, characterData: true, subtree: true });
  }

  function mark(v) {
    light(v);
    for (const m of v.ed.body.querySelectorAll(".cmark")) m.remove();
    const on = Map.groupBy((v.threads ?? []).filter((t) => t.block && !t.resolved), (t) => t.block);
    for (const [id, all] of on) {
      const row = v.ed.body.querySelector(`[data-id="${CSS.escape(id)}"]`);
      if (!row || row.tagName === "HR") continue;
      row.append(el("c-iconbutton", { className: "cmark", icon: "comment", size: "small", count: all.length, label: all.length === 1 ? "1 comment on this line" : `${all.length} comments on this line`,
        onclick: () => panel(v, null, all[0].id) }));
    }
  }

  async function read(v) {
    v.threads = (await ask({ do: "comment_list", page: v.mirror.id })).threads;
    for (const t of v.threads) if (t.at) t.stood = textOf(v, t.block)?.textContent.slice(...t.at) ?? "";
    if (!v.presses) { v.presses = true; v.ed.body.addEventListener("click", () => pressed(v)); v.ed.body.addEventListener("input", () => again(v)); painted(v); }
    mark(v);
    if (shown?.v === v && shown.el.isConnected) shown.draw();
    const others = v.threads.flatMap((t) => t.replies).flatMap((r) => [...(r.mine ? [] : [String(r.device)]), ...(r.signs ?? []).flatMap((s) => s.devices)]);
    if (others.length) writers.load(v.mirror.id, { devices: others }).then((some) => { if (some && shown?.v === v && shown.el.isConnected) shown.draw(); });
  }

  // `block`: the line a new one is for, `at`: the words of it. `thread`: the one to show
  async function panel(v, block = null, thread = null, at = null) {
    shown?.el.remove();
    const page = v.mirror.id, words_ = at && { words: textOf(v, block).textContent.slice(at.start, at.end), from: at.start };
    // where the chosen words are by now: the page may change while the comment is written
    const chosen = () => { const text = words_ && textOf(v, block), w = text && near(text.textContent, words_.words, words_.from); return w ? { from: w[0], to: w[1] } : {}; };
    const shut = () => box.remove();
    // (`sent`: once it is kept, before the threads are drawn anew)
    const done = async (action, sent) => {
      try { await flush(); await ask({ page, ...action }); sent?.(); await read(v); return true; } catch (e) { fail(e); return false; }
    };
    // a line's words, or `said`, those chosen in it; they lead there
    const quote = (id, said, to) => {
      const b = v.mirror.blocks.find((x) => x.id === id);
      return el("c-button", { className: "cquote", variant: "quiet", size: "small", disabled: !b, label: said ?? (b ? words(b) : "This line was deleted"), onclick: () => {
        if (over.matches) shut();
        v.ed.body.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "center" });
        v.ed.focusAt(id, to?.()?.[1] ?? "end");
      } });
    };
    // asked once, when the first "@" is typed; with no answer nobody is offered
    let known = null;
    const people = () => (known ??= able(page).catch(() => { known = null; return []; }));
    // what goes with the words: whom they name. (A comment waits for no answer from elsewhere)
    const saying = async (text) => { const on = text.includes("@") ? namedIn(text, await Promise.race([people(), new Promise((r) => setTimeout(r, 1500, []))])) : undefined; return { text, ...(on ? { people: on } : {}) }; };
    const fresh = el("c-field", { label: "New comment", placeholder: "Add a comment…", bare: true, lines: 3, maxlength: 10000 });
    const about = el("div", { className: "cabout" });
    const drawAbout = () => about.replaceChildren(...(block ? [quote(block, words_?.words, () => Object.values(chosen())), el("c-iconbutton", { icon: "x", size: "small", label: "Comment on the page instead", onclick: () => { block = null; drawAbout(); fresh.focus(); } })] : []));
    const list = el("div", { className: "clist" });
    const settle = (t) => el("c-button", { className: "cdone", icon: "check", label: t.resolved ? "Reopen" : "Resolve", variant: "quiet", size: "small", onclick: () => done({ do: "comment_resolve", thread: t.id, resolved: !t.resolved }) });
    // one of them. Its own person changes its words in its place; they, or whose page it is, delete it
    const changing = new Map();
    const said = (t, r) => {
      const key = `${t.id} ${r.name}`, who = el("div", { className: "cwho" }, el("span", { className: "cface", ariaHidden: "true", text: [...nameOf(r)][0].toUpperCase() }), el("b", { text: nameOf(r) }),
        el("span", { className: "cat", text: `${new Date(r.at).toLocaleString()}${r.edited ? " (edited)" : ""}`, title: r.edited ? `Edited ${new Date(r.edited).toLocaleString()}` : "" }));
      const box = el("div", { className: "cmsg", dataset: { reply: r.name ?? "" } }, who);
      const words = el("span", { className: "ctext" }, ...parts(r.text, r.people).map((p) => (p.name ? el("span", { className: "cnamed", text: p.text }) : p.text)));
      // the emoji under it: who put each there, and a press puts one's own there or takes it away
      const react = (sign, on) => done({ do: "comment_react", thread: t.id, reply: r.key, sign, on });
      const byWhom = (s) => [...new Set([...(s.mine ? ["You"] : []), ...s.devices.map((d) => writers.device(d)).filter((w) => !w?.me).map((w) => w?.name ?? "Someone else")])];
      const signs = el("div", { className: "csigns", hidden: !r.signs?.length }, ...(r.signs ?? []).map((s) => {
        const by = byWhom(s), n = Math.max(1, by.length);
        return el("button", { type: "button", className: "csign", ariaPressed: String(s.mine), title: by.join(", "), ariaLabel: `${s.sign} ${n}: ${by.join(", ")}`, onclick: () => react(s.sign, !s.mine) }, s.sign, el("b", { text: String(n) })); // a pill that is on or off
      }));
      const add = r.key && el("c-iconbutton", { className: "cadd", icon: "smile", size: "small", label: "Add a reaction", popup: "dialog", onclick: () => import("../../shared/emoji/picker.js").then((m) => m.pickEmoji({ anchor: add, used, what: "Reaction", choose: (sign) => react(sign, true) })).catch(fail) });
      const change = (text) => {
        const field = el("c-field", { label: "Edit comment", bare: true, lines: 2, maxlength: 10000, value: text, oninput: () => changing.set(key, field.value) });
        const stop = () => { changing.delete(key); box.replaceChildren(who, words, signs); };
        const save = async () => { if (field.value.trim()) done({ do: "comment_edit", thread: t.id, reply: r.name, ...await saying(field.value) }, () => changing.delete(key)); };
        changing.set(key, text);
        box.replaceChildren(who, el("div", { className: "cedit", onkeydown: (e) => {
          if (e.key === "Escape") { e.stopPropagation(); stop(); }
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); }
        } }, offers(field, people), el("div", { className: "cdo" }, el("c-button", { label: "Cancel", variant: "quiet", size: "small", onclick: stop }), el("c-button", { label: "Save", variant: "secondary", size: "small", onclick: save }))));
        return field;
      };
      if (add) who.append(add);
      if (r.name) {
        const more = el("c-iconbutton", { className: "cmore", icon: "more", size: "small", label: "Comment", popup: "menu", onclick: () => import("../../kit/menu.js").then((m) => m.menu(more, [
          r.mine && { label: "Edit", icon: "pen", onpick: () => change(r.text).focus() },
          { label: "Delete", icon: "trash", danger: true, onpick: () => import("../../kit/popup.js").then((m) => m.confirmPopup({ title: "Delete this comment?", text: "It cannot be had back.", yes: "Delete", safe: true,
            onyes: async () => { if (!await done({ do: "comment_delete", thread: t.id, reply: r.name })) throw new Error("not deleted"); } })).catch(fail) }].filter(Boolean), { label: "Comment" })).catch(fail) });
        who.append(more);
      }
      box.append(words, signs);
      if (changing.has(key)) change(changing.get(key));
      return box;
    };
    const row = (t) => {
      const answer = el("c-field", { label: "Reply", placeholder: "Reply…", bare: true, lines: 2, maxlength: 10000 });
      return el("section", { className: `cthread${t.resolved ? " resolved" : ""}`, dataset: { thread: t.id } }, t.block ? quote(t.block, t.words, () => now(v, t)) : null,
        ...t.replies.map((r) => said(t, r)),
        t.resolved ? el("div", { className: "cdo" }, settle(t)) : el("div", { className: "creply" }, offers(answer, people), el("div", { className: "cdo" }, settle(t), el("c-button", { label: "Reply", variant: "quiet", size: "small", onclick: async () => {
          if (answer.value.trim()) done({ do: "comment_reply", thread: t.id, ...await saying(answer.value) }, () => { answer.value = ""; });
        } }))));
    };
    // all of them, the open ones, those that are done, or those a person wrote in
    // (the thread that was pressed in the page is shown until one of them is chosen)
    const wrote = () => [...new Set(v.threads.flatMap((t) => t.replies).map(nameOf))].sort();
    const show = el("c-button", { className: "cwhich", variant: "quiet", size: "small", icon: "filter", hidden: true, onclick: () => import("../../kit/menu.js").then((m) => m.menu(show, [["all", "All"], ["open", "Open"], ["resolved", "Resolved"]]
      .map(([k, label]) => ({ label, checked: which === k, onpick: () => { which = k; thread = null; draw(); } })).concat(wrote().length < 2 ? [] : ["-", { heading: "By" }, ...wrote().map((by) => ({ label: by, checked: which.by === by, onpick: () => { which = { by }; thread = null; draw(); } }))]), { label: "Comments shown" })).catch(fail) });
    // what is being written stays when the threads are drawn anew
    const kept = new Map();
    const draw = () => {
      for (const s of list.querySelectorAll(".cthread")) kept.set(s.dataset.thread, s.querySelector(".creply c-field")?.value ?? "");
      const at = list.contains(document.activeElement) ? document.activeElement.closest(".cthread").dataset.thread : null;
      const seen = v.threads.filter((t) => which === "all" || t.id === thread || (which.by ? t.replies.some((r) => nameOf(r) === which.by) : Boolean(t.resolved) === (which === "resolved")));
      list.replaceChildren(...(seen.length ? seen.map((t) => row(t)) : [el("p", { className: "empty", text: v.threads.length ? (which.by ? `No comments by ${which.by}` : `No ${which} comments`) : "No comments yet" })]));
      show.label = { all: "All", open: "Open", resolved: "Resolved" }[which] ?? which.by;
      show.hidden = !v.threads.some((t) => t.resolved) && wrote().length < 2 && which === "all";
      for (const s of list.querySelectorAll(".cthread")) {
        const f = s.querySelector(".creply c-field");
        if (f && kept.get(s.dataset.thread)) f.value = kept.get(s.dataset.thread);
        if (f && s.dataset.thread === at) f.focus();
      }
    };
    const box = el("aside", { className: "cpanel", ariaLabel: "Comments", onkeydown: (e) => { if (e.key === "Escape") { e.stopPropagation(); shut(); } } },
      el("div", { className: "chead" }, el("h2", { text: "Comments" }), show, el("c-iconbutton", { className: "dbx", icon: "x", size: "small", label: "Close comments", onclick: shut })),
      el("div", { className: "cnew" }, about, offers(fresh, people), el("c-button", { label: "Comment", variant: "secondary", size: "small", onclick: async () => {
        if (!fresh.value.trim() || !await done({ do: "comment_add", ...await saying(fresh.value), ...(block ? { block, ...chosen() } : {}) })) return;
        fresh.value = "";
        block = null;
        drawAbout();
      } })), list);
    drawAbout();
    shown = { v, el: box, draw };
    document.querySelector(".pages-screen").append(box);
    try { await read(v); } catch (e) { fail(e); return; }
    if (thread) list.querySelector(`[data-thread="${CSS.escape(thread)}"]`)?.scrollIntoView({ block: "nearest" });
    else if (block) fresh.focus();
  }

  return { mark, read, panel };
}

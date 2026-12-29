// A page's comments: threads in a panel beside the page, each of the page or of
// one line, and at a line with open ones a button with how many
"use strict";

import { el } from "../../kit/dom.js";

// where the panel lies over the page (pages.css)
const over = matchMedia("(max-width: 1100px)");
const words = (b) => b.text?.trim() || b.title || b.name || "A line without words";

export function comments({ ask, fail, flush }) {
  let shown = null; // the panel: { v, el, draw }

  function mark(v) {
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
    mark(v);
    if (shown?.v === v && shown.el.isConnected) shown.draw();
  }

  // `block`: the line a new one is for. `thread`: the one to show
  async function panel(v, block = null, thread = null) {
    shown?.el.remove();
    const page = v.mirror.id;
    const shut = () => box.remove();
    // (`sent`: once it is kept, before the threads are drawn anew)
    const done = async (action, sent) => {
      try { await flush(); await ask({ page, ...action }); sent?.(); await read(v); return true; } catch (e) { fail(e); return false; }
    };
    // a line's words, which lead to it
    const quote = (id) => {
      const b = v.mirror.blocks.find((x) => x.id === id);
      return el("c-button", { className: "cquote", variant: "quiet", size: "small", disabled: !b, label: b ? words(b) : "This line was deleted", onclick: () => {
        if (over.matches) shut();
        v.ed.body.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "center" });
        v.ed.focusAt(id, "end");
      } });
    };
    const fresh = el("c-field", { label: "New comment", placeholder: "Add a comment…", bare: true, lines: 3, maxlength: 10000 });
    const about = el("div", { className: "cabout" });
    const drawAbout = () => about.replaceChildren(...(block ? [quote(block), el("c-iconbutton", { icon: "x", size: "small", label: "Comment on the page instead", onclick: () => { block = null; drawAbout(); fresh.focus(); } })] : []));
    const list = el("div", { className: "clist" });
    const settle = (t) => el("c-button", { className: "cdone", icon: "check", label: t.resolved ? "Reopen" : "Resolve", variant: "quiet", size: "small", onclick: () => done({ do: "comment_resolve", thread: t.id, resolved: !t.resolved }) });
    const row = (t) => {
      const answer = el("c-field", { label: "Reply", placeholder: "Reply…", bare: true, lines: 2, maxlength: 10000 });
      return el("section", { className: `cthread${t.resolved ? " resolved" : ""}`, dataset: { thread: t.id } }, t.block ? quote(t.block) : null,
        ...t.replies.map((r) => el("p", { className: "cmsg" }, el("b", { text: r.mine ? "You" : `Device ${String(r.device).slice(0, 4)}` }),
          el("span", { className: "cat", text: new Date(r.at).toLocaleString() }), el("span", { className: "ctext", text: r.text }))),
        t.resolved ? el("div", { className: "cdo" }, settle(t)) : el("div", { className: "creply" }, answer, el("div", { className: "cdo" }, settle(t), el("c-button", { label: "Reply", variant: "quiet", size: "small", onclick: () => {
          if (answer.value.trim()) done({ do: "comment_reply", thread: t.id, text: answer.value }, () => { answer.value = ""; });
        } }))));
    };
    // what is being written stays when the threads are drawn anew
    const kept = new Map();
    const draw = () => {
      for (const s of list.children) kept.set(s.dataset.thread, s.querySelector(".creply c-field")?.value ?? "");
      const at = list.contains(document.activeElement) ? document.activeElement.closest(".cthread").dataset.thread : null;
      list.replaceChildren(...v.threads.map((t) => row(t)));
      for (const s of list.children) {
        const f = s.querySelector(".creply c-field");
        if (f && kept.get(s.dataset.thread)) f.value = kept.get(s.dataset.thread);
        if (f && s.dataset.thread === at) f.focus();
      }
    };
    const box = el("aside", { className: "cpanel", ariaLabel: "Comments", onkeydown: (e) => { if (e.key === "Escape") { e.stopPropagation(); shut(); } } },
      el("div", { className: "chead" }, el("h2", { text: "Comments" }), el("c-iconbutton", { className: "dbx", icon: "x", size: "small", label: "Close comments", onclick: shut })),
      el("div", { className: "cnew" }, about, fresh, el("c-button", { label: "Comment", variant: "secondary", size: "small", onclick: async () => {
        if (!fresh.value.trim() || !await done({ do: "comment_add", text: fresh.value, ...(block ? { block } : {}) })) return;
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

// Pages (docs/design/pages.md, Editor): the page tree as the left sidebar
// (Private, one section per space, Shared with me) and the page beside it:
// a title and a list of blocks, each one short run of text in an editable
// element of its own. The window holds a mirror of the open page; every edit
// is applied to it at once and sent to the app in one `pages` command per
// animation frame. Nothing here holds a key or a document: the app does
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, go, fail } from "../../app.js";

const ask = (action) => invoke("pages", { action });

// the block kinds the slash menu offers, and the Markdown shortcut typed for each
export const KINDS = [
  { type: "text", label: "Text", hint: "" },
  { type: "h1", label: "Heading 1", hint: "# " },
  { type: "h2", label: "Heading 2", hint: "## " },
  { type: "h3", label: "Heading 3", hint: "### " },
  { type: "bullet", label: "Bulleted list", hint: "- " },
  { type: "number", label: "Numbered list", hint: "1. " },
  { type: "todo", label: "To-do", hint: "[] " },
  { type: "quote", label: "Quote", hint: "> " },
  { type: "code", label: "Code", hint: "```" },
  { type: "divider", label: "Divider", hint: "---" },
];

// "## title" typed at the start of a block: its kind and what is left
export function shortcut(text) {
  for (const k of KINDS) {
    if (!k.hint || k.type === "divider") continue;
    if (text.startsWith(k.hint) && (k.type !== "code" || text === k.hint)) return { type: k.type, rest: text.slice(k.hint.length) };
  }
  if (/^\d+\. /.test(text)) return { type: "number", rest: text.replace(/^\d+\. /, "") };
  if (text === "---") return { type: "divider", rest: "" };
  return null;
}

// edits waiting to go: one command per animation frame, each batch for the
// page it was made on
let queue = [];
let flushing = false;
let shown = null;
function send(edit) {
  queue.push({ page: shown, edit });
  if (flushing) return;
  flushing = true;
  requestAnimationFrame(async () => {
    const batch = queue;
    queue = [];
    flushing = false;
    // consecutive edits on one page go together, in the order made
    const runs = [];
    for (const { page, edit } of batch) {
      if (runs.at(-1)?.page === page) runs.at(-1).edits.push(edit);
      else runs.push({ page, edits: [edit] });
    }
    try { for (const r of runs) await ask({ do: "edit", page: r.page, edits: r.edits }); } catch (e) { fail(e); }
  });
}

const PRIVATE_SECTION = "private";
const SECTIONS = [["private", "Private"], ["space", null], ["shared", "Shared with me"]];

let tree = [];
let shortcuts = true;
let open = new Set();

function childrenOf(parent, section) {
  return tree.filter((n) => (n.parent ?? null) === parent && (parent !== null || n.section === section));
}

function sideRow(n, depth, page, redraw) {
  const kids = childrenOf(n.id, n.section);
  const isOpen = open.has(n.id);
  const row = el("div", { className: `pt${n.id === page ? " on" : ""}`, role: "treeitem", ariaLevel: String(depth + 1),
    ariaExpanded: kids.length ? String(isOpen) : undefined, ariaCurrent: n.id === page ? "page" : undefined },
  el("button", { type: "button", className: "twist", ariaLabel: isOpen ? "Collapse" : "Expand", hidden: !kids.length,
    onclick: () => { isOpen ? open.delete(n.id) : open.add(n.id); redraw(); } }, icon("back", 14)),
  el("button", { type: "button", className: "ptname", style: `--depth:${depth}`, onclick: () => go("pages", { page: n.id }) },
    n.icon ? el("span", { className: "emoji", text: n.icon, ariaHidden: "true" }) : icon("file", 16), el("span", { className: "label", text: n.title || "Untitled", title: n.title || "Untitled" })),
  el("button", { type: "button", className: "ptadd", ariaLabel: `Add a page inside ${n.title || "Untitled"}`,
    onclick: () => newPage(n.id, n.section) }, icon("plus", 14)));
  return [row, ...(isOpen ? kids.flatMap((k) => sideRow(k, depth + 1, page, redraw)) : [])];
}

async function newPage(parent, section) {
  try {
    const r = await ask({ do: "add_page", parent, section });
    open.add(parent);
    go("pages", { page: r.id, focus: true });
  } catch (e) { fail(e); }
}

function sidebar(page, spaces) {
  const nav = el("nav", { className: "side pages-side", ariaLabel: "Pages" });
  const draw = () => {
    const parts = [];
    for (const [key, name] of SECTIONS) {
      const groups = key === "space" ? spaces.map((s) => [s.id, s.title]) : [[key, name]];
      for (const [section, title] of groups) {
        const top = childrenOf(null, section);
        if (key === "shared" && !top.length) continue;
        parts.push(el("div", { className: "pgroup" },
          el("div", { className: "pghead" }, el("span", { text: title }),
            key === "shared" ? null : el("button", { type: "button", className: "ptadd shown", ariaLabel: `New page in ${title}`,
              onclick: () => newPage(null, section) }, icon("plus", 14))),
          el("div", { role: "tree", ariaLabel: title },
            ...(top.length ? top.flatMap((n) => sideRow(n, 0, page, draw)) : [el("span", { className: "none", text: "No pages yet" })]))));
      }
    }
    nav.replaceChildren(...parts, importer(PRIVATE_SECTION));
  };
  draw();
  return nav;
}

// a page saved as a file: Markdown, the person's to keep
async function exportPage(page) {
  try {
    const r = await ask({ do: "export", page, format: "markdown" });
    const url = URL.createObjectURL(new Blob([r.text], { type: "text/markdown" }));
    const a = el("a", { href: url, download: r.name });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
  } catch (e) { fail(e); }
}

async function copyPage(page) {
  try { go("pages", { page: (await ask({ do: "duplicate", page })).id }); } catch (e) { fail(e); }
}

// the page's icon: an emoji the person types, kept with the page
function iconPicker(page, current) {
  const field = el("input", { className: "picon", value: current, maxLength: 8, placeholder: "☺", ariaLabel: "Page icon", autocomplete: "off",
    onchange: () => {
      const v = field.value.trim();
      const n = tree.find((x) => x.id === page);
      if (n) n.icon = v;
      send({ do: "set_icon", icon: v });
      const row = document.querySelector(".pt.on .ptname");
      if (row) row.firstChild.replaceWith(v ? el("span", { className: "emoji", text: v, ariaHidden: "true" }) : icon("file", 16));
    } });
  return field;
}

// a page and what is under it, after asking
function deletePage(page) {
  const n = tree.find((x) => x.id === page);
  confirmPopup({ title: "Delete page", text: `Delete "${n?.title || "Untitled"}" and the pages inside it?`, yes: "Delete",
    onyes: async () => {
      try { await ask({ do: "delete_page", page }); } catch (e) { fail(e); throw e; }
      go("pages", { page: n?.parent ?? undefined });
    } });
}

// a Markdown file made into a new page
function importer(section) {
  const pick = el("input", { type: "file", accept: ".md,.markdown,.txt,text/markdown,text/plain", hidden: true, ariaLabel: "Markdown file",
    onchange: async () => {
      const f = pick.files[0];
      if (!f) return;
      try {
        if (f.size > 5_000_000) throw new Error("That file is too large for a page");
        const r = await ask({ do: "import", section, markdown: await f.text() });
        go("pages", { page: r.id });
      } catch (e) { fail(e); }
    } });
  return el("div", { className: "pimport" }, pick,
    el("button", { type: "button", className: "plain-btn", onclick: () => pick.click() }, icon("upload", 14), "Import Markdown"));
}

// ---- the page's blocks ----

function blockEl(b, mirror, index, focusAt) {
  if (b.type === "divider") return el("hr", { className: "blk divider", dataset: { id: b.id }, tabIndex: 0 });
  const text = el("div", { className: `txt ${b.type}`, contentEditable: "plaintext-only", spellcheck: true,
    role: "textbox", ariaLabel: KINDS.find((k) => k.type === b.type)?.label ?? "Text", ariaMultiline: "true",
    dataset: { placeholder: b.type === "text" ? "Type / for commands" : "" }, textContent: b.text ?? "" });
  const mark = b.type === "bullet" ? el("span", { className: "mark", text: "•", ariaHidden: "true" })
    : b.type === "number" ? el("span", { className: "mark", text: `${numberAt(mirror, index)}.`, ariaHidden: "true" })
      : b.type === "todo" ? el("input", { type: "checkbox", className: "tick", checked: Boolean(b.checked), ariaLabel: "Done",
        onchange: (e) => { b.checked = e.target.checked; send({ do: "set_prop", block: b.id, key: "checked", value: b.checked }); } })
        : null;
  const row = el("div", { className: `blk ${b.type}`, dataset: { id: b.id } }, mark, text);
  text.addEventListener("input", () => onInput(b, text, mirror, row));
  text.addEventListener("keydown", (e) => onKey(e, b, text, mirror, focusAt));
  return row;
}

function numberAt(mirror, i) {
  let n = 1;
  for (let j = i - 1; j >= 0 && mirror.blocks[j].type === "number"; j--) n++;
  return n;
}

function plain(t) { return t.textContent.replace(/\u200b/g, ""); }

function onInput(b, text, mirror, row) {
  let value = plain(text);
  const s = b.type === "text" && shortcuts ? shortcut(value) : null;
  if (s) {
    b.type = s.type;
    value = s.rest;
    send({ do: "set_type", block: b.id, type: s.type });
    send({ do: "set_text", block: b.id, text: value });
    b.text = value;
    redrawBlocks(mirror, b.id, value.length);
    return;
  }
  b.text = value;
  send({ do: "set_text", block: b.id, text: value });
  if (b.type !== "code" && value.startsWith("/")) slash(text, b, mirror, value.slice(1));
  else closeSlash();
}

function caret(text) {
  const sel = getSelection();
  if (!sel.rangeCount || !text.contains(sel.anchorNode)) return text.textContent.length;
  const r = sel.getRangeAt(0).cloneRange();
  r.selectNodeContents(text);
  r.setEnd(sel.anchorNode, sel.anchorOffset);
  return r.toString().length;
}

function onKey(e, b, text, mirror, focusAt) {
  const i = mirror.blocks.indexOf(b);
  if (menu && ["ArrowDown", "ArrowUp", "Enter", "Escape"].includes(e.key)) { menuKey(e); return; }
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    const at = caret(text);
    // an empty list item or quote ends the list
    if (!b.text && b.type !== "text" && b.type !== "code") {
      b.type = "text";
      send({ do: "set_type", block: b.id, type: "text" });
      redrawBlocks(mirror, b.id, 0);
      return;
    }
    const rest = (b.text ?? "").slice(at);
    const keep = (b.text ?? "").slice(0, at);
    const type = ["bullet", "number", "todo"].includes(b.type) ? b.type : "text";
    const nb = { id: `new-${crypto.randomUUID()}`, type, text: rest };
    b.text = keep;
    mirror.blocks.splice(i + 1, 0, nb);
    send({ do: "split", block: b.id, at, new: nb.id, type });
    redrawBlocks(mirror, nb.id, 0);
  } else if (e.key === "Backspace" && caret(text) === 0 && !getSelection().toString()) {
    if (b.type !== "text") {
      e.preventDefault();
      b.type = "text";
      send({ do: "set_type", block: b.id, type: "text" });
      redrawBlocks(mirror, b.id, 0);
    } else if (i > 0 && mirror.blocks[i - 1].type !== "divider") {
      e.preventDefault();
      const prev = mirror.blocks[i - 1];
      const at = (prev.text ?? "").length;
      prev.text = (prev.text ?? "") + (b.text ?? "");
      mirror.blocks.splice(i, 1);
      send({ do: "merge", block: b.id, into: prev.id });
      redrawBlocks(mirror, prev.id, at);
    }
  } else if (e.key === "ArrowUp" && i > 0 && !text.previousSibling && caretOnFirstLine(text)) {
    e.preventDefault();
    focusAt(mirror.blocks[i - 1].id, "end");
  } else if (e.key === "ArrowDown" && i < mirror.blocks.length - 1 && caretOnLastLine(text)) {
    e.preventDefault();
    focusAt(mirror.blocks[i + 1].id, 0);
  }
}

const caretOnFirstLine = (t) => caret(t) <= (t.textContent.indexOf("\n") < 0 ? t.textContent.length : t.textContent.indexOf("\n"));
const caretOnLastLine = (t) => caret(t) > t.textContent.lastIndexOf("\n");

// ---- the slash menu ----

let menu = null;
let menuAt = 0;
let menuState = null;
function closeSlash() { menu?.remove(); menu = null; menuState = null; }
function slash(text, b, mirror, query) {
  const hits = KINDS.filter((k) => k.label.toLowerCase().includes(query.toLowerCase()));
  if (!hits.length) { closeSlash(); return; }
  menuAt = Math.min(menuAt, hits.length - 1);
  menuState = { hits, b, mirror };
  menu?.remove();
  menu = el("div", { className: "slash", role: "listbox", ariaLabel: "Block types" },
    ...hits.map((k, i) => el("button", { type: "button", role: "option", ariaSelected: String(i === menuAt),
      onmousedown: (e) => { e.preventDefault(); pick(k); } }, el("span", { text: k.label }), el("kbd", { text: k.hint }))));
  text.closest(".blk").append(menu);
}
function menuKey(e) {
  e.preventDefault();
  const { hits } = menuState;
  if (e.key === "Escape") { closeSlash(); return; }
  if (e.key === "Enter") { pick(hits[menuAt]); return; }
  menuAt = (menuAt + (e.key === "ArrowDown" ? 1 : -1) + hits.length) % hits.length;
  [...menu.children].forEach((c, i) => { c.ariaSelected = String(i === menuAt); });
}
function pick(k) {
  const { b, mirror } = menuState;
  closeSlash();
  menuAt = 0;
  b.text = "";
  send({ do: "set_text", block: b.id, text: "" });
  if (k.type === "divider") {
    b.type = "divider";
    send({ do: "set_type", block: b.id, type: "divider" });
    const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
    mirror.blocks.splice(mirror.blocks.indexOf(b) + 1, 0, nb);
    send({ do: "add_block", after: b.id, new: nb.id, type: "text" });
    redrawBlocks(mirror, nb.id, 0);
    return;
  }
  b.type = k.type;
  send({ do: "set_type", block: b.id, type: k.type });
  redrawBlocks(mirror, b.id, 0);
}

// ---- drawing ----

let drawBlocks = () => {};
function redrawBlocks(mirror, focus, at) { drawBlocks(mirror, focus, at); }

function pageView(page, data, spaces) {
  const mirror = { id: page, title: data.title ?? "", blocks: data.blocks.map((b) => ({ ...b })) };
  const title = el("h1", { className: "ptitle", contentEditable: "plaintext-only", role: "textbox", ariaLabel: "Title",
    dataset: { placeholder: "Untitled" }, textContent: mirror.title,
    oninput: () => { mirror.title = plain(title); send({ do: "set_title", page, title: mirror.title });
      const n = tree.find((x) => x.id === page); if (n) { n.title = mirror.title; document.querySelector(".pt.on .label").textContent = mirror.title || "Untitled"; } },
    onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); body.querySelector(".txt")?.focus(); } } });
  const body = el("div", { className: "blocks", ariaLabel: "Page" });
  const focusAt = (id, where) => {
    const t = body.querySelector(`[data-id="${CSS.escape(id)}"] .txt`);
    if (!t) return;
    t.focus();
    const r = document.createRange();
    r.selectNodeContents(t);
    const n = where === "end" ? t.textContent.length : where;
    const node = t.firstChild;
    if (node) { r.setStart(node, Math.min(n, node.length)); r.collapse(true); } else r.collapse(true);
    const sel = getSelection();
    sel.removeAllRanges();
    sel.addRange(r);
  };
  drawBlocks = (m, focus, at) => {
    body.replaceChildren(...m.blocks.map((b, i) => blockEl(b, m, i, focusAt)));
    if (focus) focusAt(focus, at);
  };
  drawBlocks(mirror);
  // clicking the empty space under the last block adds one
  const tail = el("button", { type: "button", className: "tail", ariaLabel: "Add a block",
    onclick: () => {
      const last = mirror.blocks.at(-1);
      if (last && last.type === "text" && !last.text) { focusAt(last.id, 0); return; }
      const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
      mirror.blocks.push(nb);
      send({ do: "add_block", after: last?.id ?? null, new: nb.id, type: "text" });
      drawBlocks(mirror, nb.id, 0);
    } });
  const node = tree.find((n) => n.id === page);
  const where = spaces.find((s) => s.id === node?.section)?.title ?? { private: "Private", shared: "Shared with me" }[node?.section] ?? "";
  return el("article", { className: "pbody" },
    el("div", { className: "crumbs" }, el("span", { text: where }),
      el("span", { className: "crumb-acts" },
        el("button", { type: "button", className: "plain-btn", onclick: () => exportPage(page) }, icon("down", 14), "Export"),
        el("button", { type: "button", className: "plain-btn", onclick: () => copyPage(page) }, icon("copy", 14), "Duplicate"),
        el("button", { type: "button", className: "plain-btn", onclick: () => deletePage(page) }, icon("trash", 14), "Delete"))),
    iconPicker(page, data.icon ?? ""), title, body, tail);
}

export const pages = {
  frame: "app",
  service: "Pages",
  placeholder: "Search pages",
  render(p) {
    const wrap = el("div", { className: "pages" }, el("nav", { className: "side pages-side" }),
      el("div", { className: "pmain" }, el("div", { className: "empty", text: "Loading…" })));
    ask({ do: "open" }).then(async (o) => {
      tree = o.tree;
      shortcuts = o.prefs?.shortcuts !== false;
      const spaces = o.spaces ?? [];
      if (p.query) {
        wrap.firstChild.replaceWith(sidebar(null, spaces));
        const r = await ask({ do: "search", query: p.query });
        wrap.querySelector(".pmain").replaceChildren(el("div", { className: "psearch" },
          el("h1", { text: `Pages matching "${p.query}"` }),
          ...(r.hits.length ? r.hits.map((h) => el("button", { type: "button", className: "phit", onclick: () => go("pages", { page: h.id }) },
            icon("file", 16), el("span", { className: "what" }, el("b", { text: h.title || "Untitled" }), el("span", { text: h.snippet }))))
            : [el("div", { className: "empty", text: "No page matches" })])));
        return;
      }
      const page = p.page ?? o.last ?? tree.find((n) => !n.parent)?.id ?? null;
      for (let n = tree.find((x) => x.id === page); n?.parent; n = tree.find((x) => x.id === n.parent)) open.add(n.parent);
      wrap.firstChild.replaceWith(sidebar(page, spaces));
      const main = wrap.querySelector(".pmain");
      if (!page) {
        main.replaceChildren(el("div", { className: "none-yet" }, icon("file", 40), el("b", { text: "No pages yet" }),
          el("c-button", { label: "New page", onclick: () => newPage(null, "private") })));
        return;
      }
      shown = page;
      const data = await ask({ do: "read", page });
      main.replaceChildren(pageView(page, data, spaces));
      if (p.focus) main.querySelector(".ptitle").focus();
    }).catch((e) => {
      wrap.querySelector(".pmain").replaceChildren(el("div", { className: "empty", text: "Pages could not be read" }));
      fail(e);
    });
    return wrap;
  },
  leave() { closeSlash(); },
  // the header's search: the pages that hold the words
  onSearch(text) { go("pages", { query: text }); },
};

export const screens = { pages };

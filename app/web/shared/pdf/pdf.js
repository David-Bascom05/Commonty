// The PDF viewer's window half, shared by the apps (docs/design/pdf.md, The
// viewer's door). It imports the kit and nothing of any app: the app that
// shows a PDF hands it everything.
//
//   mountPdf(host, { session, call, title, actions, onClose })  ->  { close() }
//
// - host: the element it fills
// - session: the id the app got from its own command, from `Sessions::open`
// - call(action): the way to the shell's `pdf` command, `(a) => invoke("pdf", { action: a })`
//   as the app has it; the viewer adds `session` to every action
// - title: the name to show (the file's name); the file's own title is used when none
// - actions: what the person may do here, `[{ label, onclick }]`, each a button
//   in the bar (download, save a copy, put in a page...): the app's, not the viewer's
// - onClose: called when the person closes the viewer (the app leaves its screen)
//
// A PDF that cannot be shown is the app's file card, never this: the app asks
// `Sessions::open` first and shows its card when that fails.
"use strict";

import { el } from "../../kit/dom.js";

export function mountPdf(host, { session, call, title = "", actions = [], onClose = null }) {
  const ask = (a) => call({ ...a, session });
  const pages = el("div", { className: "pdfv-pages", role: "list", ariaLabel: "Pages" });
  const name = el("b", { className: "pdfv-name", text: title, title });
  const bar = el("div", { className: "pdfv-bar" }, name,
    el("span", { className: "pdfv-acts" },
      // the kit's button, never one made here
      ...actions.map((a) => el("c-button", { label: a.label, variant: "quiet", size: "small", onclick: a.onclick })),
      ...(onClose ? [el("c-button", { label: "Close", variant: "quiet", size: "small", onclick: () => { close(); onClose(); } })] : [])));
  const root = el("section", { className: "pdfv", ariaLabel: title || "PDF" }, bar, pages);
  host.replaceChildren(root);
  pages.append(el("div", { className: "pdfv-note", text: "Opening…" }));
  ask({ do: "info" }).then((info) => {
    if (!root.isConnected) return;
    if (!title && info.title) { name.textContent = info.title; name.title = info.title; }
    pages.replaceChildren(...info.pages.map((p, i) => el("div", { className: "pdfv-page", role: "listitem", ariaLabel: `Page ${i + 1}`,
      style: `aspect-ratio: ${p.w} / ${p.h}; max-width: ${Math.round(p.w * 1.5)}px`, dataset: { page: String(i + 1) } })));
  }).catch((e) => { if (root.isConnected) pages.replaceChildren(el("div", { className: "pdfv-note", role: "alert", text: String(e) })); });
  let closed = false;
  function close() {
    if (closed) return;
    closed = true;
    ask({ do: "close" }).catch(() => {});
    root.remove();
  }
  return { close };
}

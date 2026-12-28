// One file open, in the viewer its kind has (kinds.js); the files beside it a
// key away
"use strict";

import { el, icon } from "../../kit/dom.js";
import { go, size } from "../../app.js";
import { sizeOf } from "../../here.js";
import { kindOf, viewerOf } from "./kinds.js";
import { base, download, list, look, remove, spaceKey, upload, uploads, watch } from "./store.js";
import { copyDetails, failure, keep } from "../../kit/failure.js";

export const file = {
  frame: "app",
  service: "Files",
  sub: true,
  placeholder: "Search files",
  monty: "files.search",
  onSearch(q) { go("files", q ? { view: "search", query: q } : {}); },
  render(p) {
    const among = p.among ?? [{ name: p.name, namespace: p.namespace, size: p.size, page: p.page }];
    let at = Math.max(0, among.findIndex((t) => t.name === p.name && (t.namespace ?? null) === (p.namespace ?? null)));
    const folder = p.name.includes("/") ? p.name.slice(0, p.name.lastIndexOf("/")) : "";
    // a file of a page goes back to the page
    const up = () => (p.page ? go("pages", { page: p.page }) : go("files", { ...(p.from ?? { folder }), sel: among[at]?.namespace ? `${among[at].namespace}/${among[at].name}` : among[at]?.name }));
    const title = el("span", { className: "name" });
    const count = el("span", { className: "count" });
    const stage = el("div", { className: "fv-stage", tabIndex: 0, autofocus: true });
    const act = (label, ic, f, size) => el("c-iconbutton", { className: "fv-act", icon: ic, label, size, onclick: f });
    const step = (d) => {
      const t = among[at + d];
      // with changes not saved the app asks first
      if (t && this.unsaved()) go("file", { ...p, among, name: t.name, namespace: t.namespace });
      else if (t) { at += d; show(); }
    };
    const prev = act("Previous", "back", () => step(-1), "large"), next = act("Next", "back", () => step(1), "large");
    prev.classList.add("prev", "c-dark"); next.classList.add("next", "c-dark");
    const mid = el("div", { className: "fv-mid" }, stage);
    // saved to this computer, where the system's dialog says: how far it is, and
    // why it is not. A page's or a space's file, and an app's, is not to save here
    let unsaid = null;
    const saving = (t) => {
      unsaid?.(); unsaid = null;
      if (spaceKey() || p.page || t.namespace || t.app) return null;
      const box = el("div", { className: "fv-save" });
      let drawn = null;
      const draw = () => {
        const d = uploads()?.down, bad = d?.active ? null : d?.failed?.find((f) => f.name === t.name);
        const as = d?.active ? "on" : bad ? `bad ${bad.why}` : "";
        if (as !== drawn) {
          drawn = as;
          box.replaceChildren(...(d?.active ? [el("span", { role: "status" }), el("c-button", { label: "Stop", variant: "secondary", onclick: () => upload({ do: "downloadStop" }) })]
            : [bad ? el("span", { className: "bad" }, el("span", { text: `Not saved: ${bad.why}` }), copyDetails(keep(failure(bad.why)))) : null,
              el("c-button", { label: "Download", variant: "secondary", onclick: () => download([t]) })].filter(Boolean)));
        }
        if (d?.active) box.firstChild.textContent = `Downloading, ${size(d.sent)} of ${size(d.total)}`;
      };
      unsaid = watch(draw);
      draw(); look();
      return box;
    };
    const none = (t) => el("div", { className: "fv-other c-dark" }, icon("file", 40), el("b", { text: base(t.name) }), el("span", { text: [kindOf(t.name, true), ...[t.size ?? list()?.things.find((x) => x.name === t.name)?.size].filter((n) => n !== undefined).map(size)].join(", ") }), saving(t));
    const mayDrop = !spaceKey() && !p.page; // a page's file is the page's to delete
    const failed = (e, away) => { import("../../kit/empty.js"); return el("div", { className: "fv-other c-dark" }, el("c-empty", { quiet: true, ...(away ? { icon: "download", title: "Not on this device" } : { failure: e }), action: el("c-button", { label: "Try again", variant: "secondary", onclick: () => show() }) })); };
    // one that is not here and that no box gave: no fault of the file's
    const notHere = (t) => (t.namespace || spaceKey() ? Promise.resolve(false) : sizeOf([{ app: "files", id: t.name, title: base(t.name) }]).then((s) => s.have < s.bytes, () => false));
    let stop = null, turn = 0;
    this.unsaved = () => Boolean(stop?.holds?.());
    const end = () => { turn++; stop?.(); stop = null; unsaid?.(); unsaid = null; };
    const letGo = new AbortController();
    this.leave = () => { end(); letGo.abort(); };
    const show = () => {
      end();
      const t = among[at], mine = turn;
      title.textContent = title.title = base(t.name);
      count.textContent = among.length > 1 ? `${at + 1} of ${among.length}` : "";
      prev.hidden = at <= 0; next.hidden = at >= among.length - 1;
      stage.dataset.kind = kindOf(t.name); // no style name: `mail` and `other` are Mail's own
      // over a PDF's pages they would cover what is read or marked there
      if (kindOf(t.name) === "pdf") count.after(prev, next); else mid.append(prev, next);
      stage.replaceChildren();
      // what the app itself answered is said, and asked again; an Error is the
      // viewer's own: this file is not one it shows
      const cannot = (e) => {
        if (mine !== turn) return;
        if (e === undefined || e instanceof Error) { stage.replaceChildren(none(t)); return; }
        notHere(t).then((away) => { if (mine === turn) stage.replaceChildren(failed(e, away)); });
      };
      const view = viewerOf(t.name);
      if (!view) { cannot(); return; }
      // drawn into a box of its own: one that comes late is in no page
      const box = el("div", { className: "fv-box" });
      stage.replaceChildren(box);
      view().then((f) => f(box, t, cannot)).then((over) => { if (mine === turn) stop = over; else over?.(); }, cannot);
    };
    const drop = () => { const t = among[at]; among.splice(at, 1); at = Math.min(at, among.length - 1); this.leave(); remove([t]); up(); };
    this.up = up;
    // a letter in the search: the list of what is found, and the field, made
    // anew with the screen, goes on where it was. Not within a word an input
    // method is still writing
    const header = document.querySelector("c-header");
    const search = (e) => {
      const was = e.target, q = was.value.trim();
      if (!q || e.isComposing || !was.matches("input[type=search]")) return;
      const text = was.value, at = was.selectionStart, open = header.classList.contains("searching");
      go("files", { view: "search", query: q });
      header.classList.toggle("searching", open);
      const field = header.querySelector("input[type=search]");
      field.value = text;
      field.focus();
      field.setSelectionRange(at, at);
    };
    for (const kind of ["input", "compositionend"]) header.addEventListener(kind, search, { signal: letGo.signal });
    const page = el("div", { className: "fv", onkeydown: (e) => {
      // in a PDF every key is its viewer's: Delete there takes a page or a mark, never the file
      if (stop && kindOf(among[at].name) === "pdf") return;
      if (e.key === "ArrowRight") step(1); else if (e.key === "ArrowLeft") step(-1); else if (e.key === "Escape") up();
      else if (e.key === "Delete" && mayDrop) drop();
    } },
      el("div", { className: "fv-bar c-dark" }, act("Back", "back", up), title, count, el("span", { className: "grow" }), !mayDrop ? null : act("Delete", "trash", drop)),
      mid);
    show();
    return page;
  },
  back() { this.up?.(); return true; },
};

// One file open, in the shared viewer (shared/file/file.js); the files beside
// it a key away
"use strict";

import { el } from "../../kit/dom.js";
import { fail, go, invoke, size } from "../../app.js";
import { sizeOf } from "../../here.js";
import { barButton, fileViewer } from "../../shared/file/file.js";
import { base, bytesOf, download, known, list, look, pictureOf, read, remove, shapesOf, spaceKey, upload, uploads, watch } from "./store.js";
import { copyDetails, failure, keep } from "../../kit/failure.js";
import { openFit } from "../../fits.js";
import { readings } from "../../shared/reading/open.js";
import { translating } from "../../kit/translate.js";

const words = translating(invoke);
const reading = readings(invoke, { words, open: openFit, search: (query) => go("files", { view: "search", query }) });

// where the `pdf:` scheme answers on this system (pdf://localhost/ on Linux and Mac, http://pdf.localhost/ on Windows and Android)
const pdfBase = () => { try { return window.__TAURI__.core.convertFileSrc("", "pdf"); } catch { return "pdf://localhost/"; } };

// what can be had of the file `t` (shared/file/file.js)
function had(t, renamed) {
  // the name it was opened by: where a save says another, it was renamed meanwhile
  const { name, namespace } = t, heard = (out) => { if (out?.named) renamed(out.named); return out; }, other = (path) => list()?.things.find((x) => x.name === path);
  return {
    name, title: base(name), id: `${name} ${t.time ?? ""} ${t.size ?? ""}`,
    text: async () => {
      const v = await invoke("open_thing", { name, namespace: namespace ?? null });
      if (v.text === null) throw new Error("not text");
      return v.text;
    },
    url: async () => bytesOf(await known(t)), shapes: async () => shapesOf(await known(t)), picture: async () => pictureOf(await known(t)),
    found: t.found,
    // one that is not here and that no box gave: no fault of the file's
    away: () => (namespace || spaceKey() ? Promise.resolve(false) : sizeOf([{ app: "files", id: name, title: base(name) }]).then((s) => s.have < s.bytes, () => false)),
    // files are named by others beside them in the person's own folders alone
    beside: t.page ? undefined : async (path) => { const o = other(path); return o ? bytesOf(o) : null; },
    // the person's own Excel files are changed and saved here
    sheet: namespace || t.page || t.app || !/\.xls[xm]$/i.test(name) ? undefined : async (ask) => {
      const out = await invoke("files", { action: { do: "sheet", ask: ask.do === "open" ? { ...ask, name } : ask } });
      heard(out);
      // opened again, it is the new one that is shown
      if (ask.do === "save") { await read(); const now = list()?.things.find((x) => x.name === (t.of ?? t).name); Object.assign(t.of ?? t, { time: now?.time, size: now?.size }); }
      return out;
    },
    // a shared space's PDF has no viewer yet
    pdf: namespace ? undefined : async (room) => {
      const session = await invoke("open_pdf", { name, room });
      return { arrange: !t.page, session, call: async (action) => heard(await invoke("pdf", { action })),
        begunUrl: `${pdfBase()}${session}/begun`, tileUrl: (s, page, scale) => `${pdfBase()}${s}/${page}/${scale}` };
    },
  };
}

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
    const step = (d) => {
      const t = among[at + d];
      // with changes not saved the app asks first
      if (t && this.unsaved()) go("file", { ...p, among, name: t.name, namespace: t.namespace });
      else if (t) { at += d; show(); }
    };
    const prev = barButton("Previous", "back", () => step(-1)), next = barButton("Next", "back", () => step(1));
    prev.classList.add("prev"); next.classList.add("next");
    // a page's file is the page's to delete
    const mayDrop = !spaceKey() && !p.page;
    // saved to this computer, where the system's dialog says; under the bar how
    // far it is, or why it is not. A space's file, and an app's, is not to save here
    let unsaid = null;
    const saveOf = (t) => (p.page ? () => invoke("pages", { action: { do: "file_save", name: t.name } }).catch(fail)
      : spaceKey() || t.namespace || t.app ? undefined : () => download([t]));
    const saving = (t) => {
      unsaid?.(); unsaid = null;
      if (p.page || !saveOf(t)) return null;
      const box = el("div", { className: "fv-save c-dark" });
      let drawn = "";
      const draw = () => {
        const d = uploads()?.down, bad = d?.active ? null : d?.failed?.find((f) => f.name === t.name);
        const as = d?.active ? "on" : bad ? `bad ${bad.why}` : "";
        if (as !== drawn) {
          drawn = as;
          box.replaceChildren(...(d?.active ? [el("span", { role: "status" }), el("c-button", { label: "Stop", variant: "secondary", onclick: () => upload({ do: "downloadStop" }) })]
            : bad ? [el("span", { className: "bad" }, el("span", { text: `Not saved: ${bad.why}` }), copyDetails(keep(failure(bad.why))))] : []));
        }
        if (d?.active) box.firstChild.textContent = `Saving, ${size(d.sent)} of ${size(d.total)}`;
      };
      unsaid = watch(draw);
      draw(); look();
      return box;
    };
    const drop = () => { const t = among[at]; among.splice(at, 1); at = Math.min(at, among.length - 1); this.leave(); remove([t]); up(); };
    const v = fileViewer({ back: up, before: among.length > 1 ? [prev, next] : [], after: mayDrop ? [barButton("Delete", "trash", drop)] : [], words, reading });
    this.unsaved = v.holds;
    const letGo = new AbortController();
    this.leave = () => { v.stop(); unsaid?.(); unsaid = null; letGo.abort(); };
    const show = () => {
      const t = { ...among[at], page: p.page, of: among[at] };
      prev.disabled = at <= 0; next.disabled = at >= among.length - 1;
      v.show({ ...had(t, (now) => { Object.assign(t.of, { name: now }); t.name = now; if (among[at] === t.of) v.named(base(now)); }), size: t.size ?? list()?.things.find((x) => x.name === t.name)?.size, note: among.length > 1 ? `${at + 1} of ${among.length}` : "", save: saveOf(t), saving: saving(t) });
    };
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
    v.node.addEventListener("keydown", (e) => {
      // a key of the viewer's own is no step to the next file: in a PDF Delete takes a page or a mark, never the file
      if (v.takes(e) && (e.key !== "Escape" || v.stage.dataset.kind === "pdf")) return;
      if (e.key === "ArrowRight") step(1); else if (e.key === "ArrowLeft") step(-1); else if (e.key === "Escape") up();
      else if (e.key === "Delete" && mayDrop) drop();
    });
    show();
    return v.node;
  },
  back() { this.up?.(); return true; },
};

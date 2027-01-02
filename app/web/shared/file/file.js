// A file open in the app: the one place every app opens a file in, whatever
// kind it is (docs/design/previews.md, A file open). One bar everywhere: Back,
// the name, what the app itself does with the file, and Save; under it the
// kind's viewer (kinds.js) with its own buttons. `words`: the app's Translate
// (kit/translate.js), for what is there to be read. `reading`: the text in
// pictures and scanned pages, and what the app does with it (shared/reading/open.js).
//
//   const v = fileViewer({ back, before, after });  v.show(file);
//
// An app hands over a file as what can be had of it, and leaves out what can't:
//   name    its path; the last part is shown, or `title` where the name is not one to read
//   size    in bytes, if known
//   note    a word beside the name ("2 of 7")
//   id      which bytes these are: another one for a changed file
//   save()  saves it where the person says; `saving` an element that says how far
//   plain()  how the app itself shows its text, beside what is drawn; link(path)  the page of another file
//   text()  its text; throws an Error where it is none, or what the app answered
//   url()   where its bytes answer to ranges, or null: for video, sound and what is drawn
//   shapes()  the same for what the app makes of a 3D file or a DWG
//   beside(path)  the address of another file, for one that names others
//   picture()  the address of a picture of it, as the device draws it
//   away()  whether it is not on this device, asked when the app gave none of it
//   found   what a search found in it, to open it there (found.js)
//   sheet(ask)  what a change of an Excel file is asked of (preview/sheets-edit.js), where it may be changed
//   pdf(room)  opens it as a PDF: what `mountPdf` is handed, with its session
"use strict";

import { el, icon } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { kindOf, viewerOf } from "./kinds.js";

adopt("file", `
.fv { flex: 1; min-height: 0; display: flex; flex-direction: column; background: var(--navy-deep); }
.fv-bar { flex-shrink: 0; display: flex; align-items: center; gap: 6px; height: 56px; padding: 0 16px; }
.fv-bar .name { min-width: 0; font-weight: 600; font-size: var(--t-md); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; margin-left: 6px; }
.fv-bar .count { flex-shrink: 0; font-size: var(--t-sm); color: var(--head-ink); margin-left: 8px; }
.fv-bar .grow { flex: 1; }
.fv-bar .next .icon { transform: rotate(180deg); }
.fv [hidden] { display: none; }
.fv-stage { flex: 1; min-width: 0; min-height: 0; display: flex; align-items: center; justify-content: center; padding: 0 20px 20px; outline: 0 !important; border-radius: 0; overflow: auto; }
.fv-stage:focus-visible { border-radius: 0; }
.fv-stage:is([data-kind=picture], [data-kind=pdf], [data-kind=model], [data-kind=drawing], [data-kind=table], [data-kind=sheets], [data-kind=document]) { padding: 0; overflow: hidden; }
.fv-stage:is([data-kind=text], [data-kind=code], [data-kind=markdown]) { align-items: stretch; }
.fv-page { width: 860px; max-width: 100%; box-sizing: border-box; overflow: auto; background: var(--paper); color: var(--ink); border-radius: var(--r-sm); }
.fv-page.plain { padding: 32px 40px; font: var(--t-sm)/1.6 var(--mono); white-space: pre-wrap; overflow-wrap: anywhere; }
.fv-page.md { padding: 32px 48px; font-size: var(--t-md); line-height: 1.6; }
.fv-stage .fv-other { align-self: center; }
.fv-other { display: flex; flex-direction: column; align-items: center; gap: 12px; color: var(--head-ink); }
.fv-other b { color: var(--ink); font-size: var(--t-md); }
.fv-other c-button { margin-top: 8px; }
.fv-box { position: relative; flex: 1; min-width: 0; min-height: 0; align-self: stretch; display: flex; justify-content: center; }
.fv-box > c-preview { flex: 1; }
.fv-box > .c-tr { display: flex; flex-direction: column; width: 860px; max-width: 100%; min-height: 0; }
.fv-box > .c-tr > .c-tr-bar { flex: none; margin: 8px 0; } .fv-box > .c-tr > .fv-page { flex: 1; width: auto; }
.fv-pic, .fv-video { max-width: 100%; max-height: 100%; min-width: 0; margin: auto; object-fit: contain; }
.fv-laid { position: absolute; pointer-events: none; }
.fv-own { position: relative; flex: 1; min-height: 0; display: flex; align-items: center; justify-content: center; background: var(--ground); }
.fv-video { width: 100%; height: 100%; }
.fv-box audio { margin: auto; width: min(480px, 90%); }
@media (max-width: 720px) {
  .fv-bar { padding: 0 6px; gap: 0; }
  .fv-stage { padding: 0; }
  .fv-page { border-radius: 0; }
  .fv-page.plain, .fv-page.md { padding: 20px; }
}
`);

const lastOf = (path) => path.slice(path.lastIndexOf("/") + 1);
const titleOf = (file) => file.title ?? lastOf(file.name);
const bytes = (n) => { let u = 0; for (; n >= 1000 && u < 4; u++) n /= 1000; return `${u ? n.toFixed(1) : n} ${["B", "KB", "MB", "GB", "TB"][u]}`; };

/** A button of the bar, for an app's own too */
export const barButton = (label, sign, f) => el("c-iconbutton", { className: "fv-act", icon: sign, label, onclick: f });

// what of a file is words on the page, for its translation
const READ = ":scope > .fv-page:not(c-code), .pv-paper > .side";

export function fileViewer({ back, before = [], after = [], words, reading }) {
  const name = el("span", { className: "name" }), count = el("span", { className: "count" });
  const save = barButton("Save", "download", () => saves?.());
  const translate = barButton("Translate", "translate", () => { words.node(readable(), { onclose: () => told() }); told(); });
  translate.hidden = true;
  // the text of a picture or a scanned page: taken whole, or read at a press
  const inside = reading?.(() => {
    text.hidden = !inside.can || inside.none;
    text.disabled = inside.busy;
    text.label = inside.has ? "Select the text" : inside.busy ? "Reading the text" : "Read the text";
  });
  const text = barButton("Read the text", "text", () => inside.press());
  text.hidden = true;
  const readable = () => (["text", "markdown", "document"].includes(stage.dataset.kind) ? stage.firstElementChild?.querySelector(READ) : null);
  const told = () => { const i = words?.item(readable); translate.hidden = !i; if (i && translate.label !== i.label) { translate.label = i.label; translate.pressed = i.label !== "Translate"; } };
  const stage = el("div", { className: "fv-stage", tabIndex: 0, autofocus: true });
  // a document is drawn after its viewer has come
  if (words) words.ready().then(() => { told(); new MutationObserver(told).observe(stage, { childList: true, subtree: true, attributeFilter: ["data-state"] }); });
  const said = el("div", { className: "fv-said" });
  const node = el("div", { className: "fv" },
    el("div", { className: "fv-bar c-dark" }, back ? barButton("Back", "back", back) : null, name, count, el("span", { className: "grow" }), ...before, text, translate, save, ...after),
    said, stage);
  let stop = null, saves = null, turn = 0;
  const end = () => { turn++; inside?.shut(); stop?.(); stop = saves = null; };

  const card = (file) => el("div", { className: "fv-other c-dark" }, icon("file", 40), el("b", { text: titleOf(file) }),
    el("span", { text: [kindOf(file.name, true), ...[file.size].filter((n) => n !== undefined && n !== null).map(bytes)].join(", ") }));
  const failed = (e, away, again) => {
    import("../../kit/empty.js");
    return el("div", { className: "fv-other c-dark" }, el("c-empty", { quiet: true, ...(away ? { icon: "download", title: "Not on this device" } : { failure: e }), action: el("c-button", { label: "Try again", variant: "secondary", onclick: again }) }));
  };

  function show(file) {
    end();
    const mine = turn;
    name.textContent = name.title = titleOf(file);
    count.textContent = file.note ?? "";
    saves = file.save;
    save.hidden = !saves;
    said.replaceChildren(...[file.saving].filter(Boolean));
    stage.dataset.kind = kindOf(file.name); // no style name: `mail` and `other` are Mail's own
    // what the app itself answered is said, and asked again; an Error is the
    // viewer's own: this file is not one it shows
    const cannot = (e) => {
      if (mine !== turn) return;
      if (e === undefined || e instanceof Error) { stage.replaceChildren(card(file)); return; }
      Promise.resolve(file.away?.()).then((away) => { if (mine === turn) stage.replaceChildren(failed(e, away, () => show(file))); });
    };
    const view = viewerOf(file.name);
    if (!view) { cannot(); return; }
    // drawn into a box of its own: one that comes late is in no page
    const box = el("div", { className: "fv-box" });
    stage.replaceChildren(box);
    view().then((f) => f(box, file, cannot, inside)).then((over) => {
      if (mine !== turn) { over?.(); return; }
      stop = over;
      // a viewer that saves what is open itself does so for the bar
      if (over?.save) { saves = over.save; save.hidden = false; }
    }, cannot);
  }
  return {
    node, stage, show, stop: () => { end(); text.hidden = true; },
    /** the file that is open has another name now */
    named(now) { name.textContent = name.title = now; },
    /** changed and not saved */
    holds: () => Boolean(stop?.holds?.()),
    /** the viewer has this key: only Escape is the app's in a PDF, and nothing in what is drawn or played */
    takes: (e) => e.defaultPrevented || stage.dataset.kind === "pdf" || Boolean(e.target.closest?.(".fv-box")),
  };
}

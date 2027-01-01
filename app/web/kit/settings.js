import { Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";
import "./search.js";
import "./sections.js";
import "./sidenav.js";

// An app's settings over the window's whole width (docs/design/app.md, One
// look): its sections in a list on the left, the picked one on the right.
// `sections`: [{ key, label, icon, find }]; `active`: the key shown; `body`:
// its page, a <c-sections>; one section alone has no list. `find`: what a
// search looks for in a section, its rows' titles and its headings as they
// stand there, or [title, other words for it]; with many of them there is a
// search field. `label`: the page's name, over the list or over the section
// alone. `back`: where the arrow goes, in words ("Movies").
// `inside`: something opened in a section, over its page: { up (where its
// arrow goes, in words), onup, head (with its h1.page-title; else the section's name) }.
// On a phone the list comes first and a section opens over it (`open`).
// Fires "pick" (detail: a key) and "back": the arrow, Esc, and on a phone
// Esc in an open section, whose detail is then "list"
adopt("settings", `
c-settings { --sect-gap: 36px; flex: 1; display: flex; min-width: 0; }
c-settings > .side { width: 264px; flex-shrink: 0; padding: 28px 12px; border-right: 1px solid var(--line); }
c-settings > .side > div { position: sticky; top: 28px; display: flex; flex-direction: column; gap: 14px; }
c-settings > .side c-search { width: auto; }
c-settings > .side .name { margin: 0; padding: 0 12px; font: 700 var(--t-lg)/1.25 var(--sans); color: var(--navy); }
c-settings > .side .none { margin: 0; padding: 0 12px; font-size: var(--t-sm); color: var(--ink-3); }
c-settings > .page { flex: 1; min-width: 0; padding: 32px 48px 48px; display: flex; flex-direction: column; gap: 24px; }
c-settings .page-title { margin: 0; font: 700 24px/1.25 var(--sans); letter-spacing: -.01em; color: var(--navy); }
c-settings c-button.to { align-self: flex-start; margin: 0 0 -16px -14px; }
c-settings .side c-button.to { margin: 0; }
c-settings c-row .title .text { white-space: normal; overflow-wrap: anywhere; }
c-settings :not(.tab) > .sect + .sect { margin-top: var(--sect-gap); }
/* room to spare: what changes a row stands beside its words, all of them in one line, not at the far end */
c-settings .roomy c-row:not(:has(.rename)) > .body { flex: 0 1 360px; }
c-settings .roomy c-row > .body:has(+ .acts:empty) { flex: 1 1 160px; }
c-settings .roomy c-row > .acts { margin-left: 0; justify-content: flex-start; }
c-settings .roomy c-row:not(:has(.rename, .ask)) { flex-wrap: nowrap; }
c-settings .roomy c-row:not(:has(.rename, .ask)) > .acts { flex-shrink: 0; flex-wrap: nowrap; }
c-settings .roomy .sect-head { justify-content: flex-start; gap: 20px; }
c-settings .found { animation: c-found 2s ease-out; }
@keyframes c-found { from, 40% { background: var(--picked); } }
@media (prefers-reduced-motion: reduce) { c-settings .found { animation: none; } }
@media (max-width: 1000px) { c-settings > .side { width: 208px; } c-settings > .page { padding: 28px 24px 40px; } }
@media (max-width: 720px) {
  c-settings { --sect-gap: 28px; flex-direction: column; }
  c-settings > .side { width: auto; padding: 16px; border-right: 0; }
  c-settings > .side > div { position: static; }
  c-settings > .page { padding: 20px 16px; gap: 20px; }
  c-settings .page-title { font-size: 22px; }
  /* a short name and its choice share a line */
  c-settings c-row:has(c-select.bare) > .body { flex-basis: 110px; }
  /* the header has the arrow there */
  c-settings c-button.to.to { display: none; }
  c-settings.listed.open > .side, c-settings.listed:not(.open) > .page { display: none; }
}
`);

// as many things to find as are worth a field
const MANY = 12;
const narrow = matchMedia("(max-width: 720px)");
const plain = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** What a search finds: [{ key, title, label }], titles that begin with the words first */
export function found(sections, text) {
  const words = plain(text).split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const all = [];
  for (const s of sections) {
    for (const f of [s.label, ...(s.find ?? [])]) {
      const [title, more = ""] = [f].flat();
      const said = plain(`${title} ${more} ${s.label}`);
      if (words.every((w) => said.includes(w)) && !all.some((a) => a.key === s.key && a.title === title)) all.push({ key: s.key, title, label: s.label });
    }
  }
  const rank = (a) => (plain(a.title).startsWith(words[0]) ? 0 : words.every((w) => plain(a.title).includes(w)) ? 1 : 2);
  return all.sort((a, b) => rank(a) - rank(b));
}

// what was picked in a search, looked for on the page that is drawn next
let sought = null;

class Settings extends Kit {
  build() {
    const all = this._sections ?? [], active = this.opt("active"), label = this.opt("label", ""), back = this.opt("back", "");
    const at = all.find((s) => s.key === active) ?? all[0], listed = all.length > 1;
    this.classList.toggle("listed", listed);
    this.classList.toggle("open", Boolean(this.opt("open", false)));
    const arrow = () => (back ? el("c-button", { className: "to", label: back, icon: "back", variant: "quiet", size: "small", onclick: () => this.leave() }) : null);
    const inside = this._inside;
    const up = inside ? el("c-button", { className: "to", label: inside.up, icon: "back", variant: "quiet", size: "small", onclick: () => inside.onup() }) : listed ? null : arrow();
    const page = el("div", { className: "page" }, up, inside?.head ?? el("h1", { className: "page-title", text: listed || !label ? at?.label ?? "" : label }), this._body ?? null);
    if (listed) this.append(el("nav", { className: "side" }, this.side(all, at, label, arrow())));
    this.append(page);
    this.seek(page, at?.key);
  }
  side(all, at, label, arrow) {
    const list = el("c-sidenav", { tabs: all, active: at.key, label: label || "Settings", onchange: (e) => { e.stopPropagation(); this.pick(e.detail); } });
    const none = el("p", { className: "none", role: "status", hidden: true, text: "Nothing found" });
    const box = el("div", {}, arrow, label ? el("h1", { className: "name", text: label }) : null);
    if (all.reduce((n, s) => n + (s.find?.length ?? 0), 0) > MANY) {
      let hits = [];
      const field = el("c-search", { label: "Search settings", size: "small",
        oninput: (e) => {
          const text = e.detail;
          hits = found(all, text);
          none.hidden = !text || hits.length > 0;
          list.update(text ? { tabs: hits.map((h, i) => ({ key: String(i), label: h.title, note: h.title === h.label ? "" : h.label })), active: undefined } : { tabs: all, active: at.key });
        },
        onkeydown: (e) => {
          // the key is the search's: it must not go on to what the keyboard is at next
          if (e.key === "Enter") { e.preventDefault(); if (hits.length) this.pick(0, hits); }
          if (e.key === "ArrowDown") { e.preventDefault(); list.querySelector("button")?.focus(); }
        } });
      box.append(field);
      this.hits = () => (field.value.trim() ? hits : null);
    }
    box.append(list, none);
    return box;
  }
  pick(key, hits = this.hits?.()) {
    const hit = hits?.[Number(key)];
    sought = hit ? { key: hit.key, title: hit.title, until: Date.now() + 5000 } : null;
    this.dispatchEvent(new CustomEvent("pick", { detail: hit?.key ?? key }));
    // drawn anew by now: the keyboard stays in the list
    if (!hit && !narrow.matches) document.querySelector("c-settings c-sidenav")?.focusActive();
  }
  // the row that was looked for, once the page has it: some come late
  seek(page, key) {
    if (sought?.key !== key) return;
    const { title, until } = sought;
    sought = null;
    const look = () => {
      if (!page.isConnected) return Date.now() > until;
      const words = [...page.querySelectorAll("c-row .title .text, h2, c-button button")].find((e) => e.textContent.trim() === title);
      if (!words) return Date.now() > until;
      const row = words.closest("c-row, c-button") ?? words.closest("section") ?? words;
      row.scrollIntoView({ block: "center" });
      row.classList.add("found");
      // the row and not its button, which the key still held would press
      row.tabIndex = -1;
      row.focus({ preventScroll: true });
      return true;
    };
    const late = new MutationObserver(() => { if (look()) late.disconnect(); });
    queueMicrotask(() => { if (!look()) late.observe(page, { childList: true, subtree: true }); });
  }
  leave() { if (this._inside) this._inside.onup(); else this.dispatchEvent(new CustomEvent("back", { detail: narrow.matches && this.classList.contains("listed") && this.classList.contains("open") ? "list" : "out" })); }
  connectedCallback() {
    super.connectedCallback();
    // a menu or a dialog over the page takes Esc first, and a field being typed in keeps it
    this.esc ??= (e) => {
      if (e.key !== "Escape" || e.defaultPrevented || e.target.closest?.("input:not([type=checkbox], [type=radio], [type=range]), textarea, select, [contenteditable]")) return;
      this.leave();
    };
    document.addEventListener("keydown", this.esc);
  }
  disconnectedCallback() { document.removeEventListener("keydown", this.esc); }
}
prop(Settings, "sections", "active", "body", "label", "back", "inside", "open");
customElements.define("c-settings", Settings);

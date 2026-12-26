// Building the page's elements: properties only, never markup
"use strict";

// el("button", { className: "act", text: "Save", onclick }, child, ...)
export function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined) continue;
    if (k === "text" && !tag.includes("-")) e.textContent = v;
    else if (k === "dataset") Object.assign(e.dataset, v);
    // a part's own handler is a property it calls (`handlers`), not an event
    else if (k.startsWith("on") && typeof v === "function" && !e.constructor.handlers?.includes(k)) e.addEventListener(k.slice(2), v);
    else e[k] = v;
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    e.append(typeof c === "string" ? document.createTextNode(c) : c);
  }
  return e;
}

// an icon from kit/icons, coloured by the text around it
export function icon(name, size) {
  return el("span", { className: `icon i-${name}${size ? ` s${size}` : ""}`, ariaHidden: "true" });
}

// a custom element that builds its insides once, when first put on the page
export class Kit extends HTMLElement {
  // made before its part was loaded (a screen asks for its own as it opens):
  // what was set on it meanwhile is set again
  constructor() {
    super();
    for (const [k, v] of Object.entries(this)) { delete this[k]; this[k] = v; }
  }
  connectedCallback() {
    if (this.built) return;
    this.built = true;
    this.build();
  }
  // an attribute written in index.html, or a property set before
  opt(name, fallback) {
    if (this[`_${name}`] !== undefined) return this[`_${name}`];
    return this.hasAttribute(name) ? this.getAttribute(name) : fallback;
  }
  // several properties at once, rebuilt once
  update(props) {
    this.hold?.();
    for (const [k, v] of Object.entries(props)) this[`_${k}`] = v;
    this.rebuild();
  }
  rebuild() {
    if (!this.built) return;
    // whoever was typing in its input goes on, at the same place
    const typing = this.input && document.activeElement === this.input;
    const from = typing ? this.input.selectionStart : null, to = typing ? this.input.selectionEnd : null;
    this.replaceChildren();
    this.build();
    if (typing) this.input.focus({ preventScroll: true });
    if (from !== null) this.input.setSelectionRange(from, to);
  }
}

// a property that rebuilds the element when it changes. A part a person types
// in or ticks has hold(): it keeps what is there now, to be built again with
export function prop(cls, ...names) {
  for (const name of names) {
    Object.defineProperty(cls.prototype, name, {
      get() { return this.opt(name); },
      set(v) { this.hold?.(); this[`_${name}`] = v; this.rebuild(); },
      configurable: true,
    });
  }
}

// A link to one of the page's own places: an ordinary click fires "go"
// (detail: the href) for the page to draw that place itself. On the web
// (<html class="web">) a click with a modifier key opens it as the browser
// would; in the app nothing ever leaves the window
export function link(href, props = {}, ...children) {
  return el("a", { href, ...props, onclick: (e) => {
    if (e.button !== 0) return;
    const web = document.documentElement.classList.contains("web");
    if (web && (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey)) return;
    e.preventDefault();
    e.currentTarget.dispatchEvent(new CustomEvent("go", { bubbles: true, detail: href }));
  } }, ...children);
}

// what the keyboard can reach
export const FOCUSABLE = "a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])";

// Tab goes round inside `box`
export function wrapTab(e, box) {
  const all = [...box.querySelectorAll(FOCUSABLE)].filter((x) => x.tabIndex >= 0 && x.getClientRects().length);
  if (!all.length) { e.preventDefault(); return; }
  const at = document.activeElement, first = all[0], last = all[all.length - 1];
  if (e.shiftKey ? at === first || !box.contains(at) || at === box : at === last || !box.contains(at)) {
    e.preventDefault();
    (e.shiftKey ? last : first).focus();
  }
}

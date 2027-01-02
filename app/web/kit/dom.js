// Building the page's elements: properties only, never markup
"use strict";

export const touch = () => globalThis.matchMedia?.("(pointer: coarse)").matches === true;

// el("button", { className: "act", text: "Save", onclick }, child, ...)
export function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined) continue;
    // a search is rarely what a screen was opened for (focusFirst)
    if (k === "autofocus" && props.type === "search" && touch()) continue;
    if (k === "text" && !tag.includes("-")) e.textContent = v;
    else if (k === "dataset") Object.assign(e.dataset, v);
    else if (k.startsWith("on") && typeof v === "function") e.addEventListener(k.slice(2), v);
    else e[k] = v;
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    e.append(typeof c === "string" ? document.createTextNode(c) : c);
  }
  return e;
}

// Focus what a page or a panel starts with. Under a finger a field nobody
// asked for waits for a tap: it would bring the keyboard up over the rest
export function focusFirst(e) {
  if (touch() && e?.matches("input:not([autofocus])")) return;
  e?.focus();
}

// an icon from kit/icons, coloured by the text around it
export function icon(name, size) {
  return el("span", { className: `icon i-${name}${size ? ` s${size}` : ""}`, ariaHidden: "true" });
}

// a custom element that builds its insides once, when first put on the page
export class Kit extends HTMLElement {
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
    for (const [k, v] of Object.entries(props)) this[`_${k}`] = v;
    this.rebuild();
  }
  rebuild() {
    if (!this.built) return;
    this.replaceChildren();
    this.build();
  }
}

// a property that rebuilds the element when it changes
export function prop(cls, ...names) {
  for (const name of names) {
    Object.defineProperty(cls.prototype, name, {
      get() { return this.opt(name); },
      set(v) { this[`_${name}`] = v; this.rebuild(); },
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

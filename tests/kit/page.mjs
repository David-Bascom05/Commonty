// A page for the kit's parts in node: elements that are made, put on it, read
// and told of events, as far as the parts ask. What a real page does with a
// value, a tick and the focus is done here the same way
class Node extends EventTarget {
  constructor() { super(); this.childNodes = []; this.parentNode = null; this.dataset = {}; this.className = ""; }
  get children() { return this.childNodes.filter((n) => n instanceof HTMLElement); }
  get firstChild() { return this.childNodes[0] ?? null; }
  get lastChild() { return this.childNodes.at(-1) ?? null; }
  get isConnected() { return this === document.body || Boolean(this.parentNode?.isConnected); }
  get textContent() { return this.childNodes.map((n) => n.textContent).join(""); }
  set textContent(t) { this.replaceChildren(...(t ? [String(t)] : [])); }
  append(...nodes) {
    for (const n of nodes.map((x) => (x instanceof Node ? x : new Text(String(x))))) {
      n.remove();
      n.parentNode = this;
      this.childNodes.push(n);
      if (n.isConnected) for (const e of [n, ...all(n)]) e.connectedCallback?.();
    }
  }
  remove() {
    if (!this.parentNode) return;
    // an element taken away has the focus no more
    if (document.activeElement && (this === document.activeElement || this.contains(document.activeElement))) document.activeElement = document.body;
    this.parentNode.childNodes = this.parentNode.childNodes.filter((n) => n !== this);
    this.parentNode = null;
  }
  replaceWith(node) {
    const at = this.parentNode, i = at.childNodes.indexOf(this);
    this.remove();
    at.append(node);
    at.childNodes.splice(i, 0, at.childNodes.pop());
  }
  replaceChildren(...nodes) { for (const n of [...this.childNodes]) n.remove(); this.append(...nodes); }
  contains(n) { return n === this || all(this).includes(n); }
  closest() { return null; }
}
class Text extends Node {
  constructor(data) { super(); this.data = data; }
  get textContent() { return this.data; }
}
const all = (n) => n.childNodes.flatMap((c) => [c, ...all(c)]);
globalThis.HTMLElement = class HTMLElement extends Node {
  get classList() {
    const now = () => this.className.split(" ").filter(Boolean);
    return {
      contains: (c) => now().includes(c),
      add: (c) => { if (!now().includes(c)) this.className = [...now(), c].join(" "); },
      remove: (c) => { this.className = now().filter((x) => x !== c).join(" "); },
      toggle(c, on = !this.contains(c)) { this[on ? "add" : "remove"](c); },
    };
  }
  hasAttribute() { return false; }
  // tag names, classes and a comma: all the parts ask for
  querySelectorAll(q) { return q.split(",").flatMap((one) => all(this).filter((n) => (one.trim().startsWith(".") ? n.classList?.contains(one.trim().slice(1)) : n.tagName === one.trim()))); }
  querySelector(q) { return this.querySelectorAll(q)[0] ?? null; }
  focus() { document.activeElement = this; }
  click() { this.dispatchEvent(new Event("click")); }
};
class Input extends HTMLElement {
  constructor() { super(); this.value = ""; this.selectionStart = this.selectionEnd = 0; }
  setSelectionRange(a, b) { this.selectionStart = a; this.selectionEnd = b; }
}
const parts = new Map();
globalThis.customElements = { define: (name, cls) => parts.set(name, cls), get: (name) => parts.get(name) };
globalThis.CSSStyleSheet = class { replaceSync() { /* no styles here */ } };
globalThis.document = {
  adoptedStyleSheets: [], activeElement: null,
  createElement(tag) {
    const e = new (parts.get(tag) ?? (["input", "textarea"].includes(tag) ? Input : HTMLElement))();
    e.tagName = tag;
    return e;
  },
  createTextNode: (data) => new Text(data),
  querySelector: (q) => document.body.querySelector(q),
  querySelectorAll: (q) => document.body.querySelectorAll(q),
  addEventListener() { /* the page's own listeners: none is told of here */ },
};
globalThis.window = { addEventListener() { /* as the document's */ }, removeEventListener() { /* none was told of */ } };
globalThis.MutationObserver = class { observe() { /* tells of nothing */ } disconnect() { /* nor before */ } };
document.body = new HTMLElement();

export const settled = () => new Promise((done) => { setTimeout(done, 5); });
// typed by a person: the text, where the cursor is, and the event
export function type(input, text) {
  input.focus();
  input.value = text;
  input.setSelectionRange(text.length, text.length);
  input.dispatchEvent(new Event("input"));
}

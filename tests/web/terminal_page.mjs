// The kit's stand-in page (tests/kit/page.mjs) with what a terminal asks of
// one besides: sizes, styles, and frames
import "../kit/page.mjs";

export { settled } from "../kit/page.mjs";
export const all = (n) => n.childNodes.flatMap((c) => [c, ...all(c)]);

const styles = new WeakMap(), P = HTMLElement.prototype;
Object.defineProperties(P, {
  style: { get() { if (!styles.has(this)) styles.set(this, { setProperty(k, v) { this[k] = v; } }); return styles.get(this); } },
  clientWidth: { get: () => 640 },
  clientHeight: { get: () => 360 },
  offsetHeight: { get() { return parseFloat(this.style.height) || 0; } },
  nextSibling: { get() { const all = this.parentNode?.childNodes ?? []; return all[all.indexOf(this) + 1] ?? null; } },
  after: { value(node) { node.remove(); const place = this.parentNode, i = place.childNodes.indexOf(this) + 1; place.append(node); place.childNodes.splice(i, 0, place.childNodes.pop()); } },
  // no further down than there is
  scrollTop: {
    get() { return this.scrolled ?? 0; },
    set(v) { this.scrolled = Math.max(0, Math.min(v, (this.children[0]?.offsetHeight ?? 0) - this.clientHeight)); },
  },
});
// the hundred letters a cell is measured by
P.getBoundingClientRect = () => ({ top: 0, left: 0, bottom: 360, right: 800, width: 800, height: 18 });
globalThis.ResizeObserver = class { observe() { /* a test says when */ } disconnect() { /* as above */ } };
globalThis.requestAnimationFrame = () => 1;
globalThis.cancelAnimationFrame = () => { /* none was asked for */ };

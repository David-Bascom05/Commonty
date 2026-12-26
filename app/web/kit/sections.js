// A page of sections over the window's whole width (docs/design/app.md, One
// look): <c-sections> puts its <section>s in two columns where two fit, each
// in the column that is shorter so far, and in one, in their order, where
// not. Anything else in it, a section alone between such things, and one of
// class "wide" take the whole width. A section keeps its column once the page
// is used: a row that opens under the pointer never sends another away
"use strict";

// the narrowest a column is, and the space between two (kit.css has it too)
const COLUMN = 480, GAP = 32, ROOMY = 640;

/** Which column each of a run of sections goes in, by their heights: 0 left, 1 right */
export function sides(heights) {
  const tall = [0, 0];
  return heights.map((h) => {
    const at = tall[1] < tall[0] ? 1 : 0;
    tall[at] += h;
    return at;
  });
}

/** The sections side by side: each run between things as wide as the page, with nothing for one alone */
export function runs(children, beside) {
  const out = [[]];
  for (const c of children) {
    if (beside(c)) out.at(-1).push(c); else out.push([]);
  }
  return out.filter((r) => r.length > 1);
}

class Sections extends HTMLElement {
  connectedCallback() {
    this.used ??= false;
    if (!this.nodes) {
      this.nodes = new MutationObserver(() => { this.watch(); this.place(); });
      // its size or a section's changed: placed in the next frame, never inside
      // the observer, where a change of size would be told as an error
      this.sizes = new ResizeObserver(() => { cancelAnimationFrame(this.next); this.next = requestAnimationFrame(() => this.place()); });
      for (const did of ["pointerdown", "keydown"]) this.addEventListener(did, () => { this.used = true; }, true);
    }
    this.watch();
    // whoever builds the page has put it on it whole by then, and nothing is painted yet
    queueMicrotask(() => this.place());
  }
  disconnectedCallback() {
    this.nodes.disconnect();
    this.sizes.disconnect();
    cancelAnimationFrame(this.next);
  }
  watch() {
    this.nodes.disconnect();
    this.sizes.disconnect();
    this.nodes.observe(this, { childList: true });
    this.sizes.observe(this);
    // one shown or hidden is placed before it is painted
    for (const c of this.children) { this.nodes.observe(c, { attributeFilter: ["hidden"] }); this.sizes.observe(c); }
  }
  place() {
    if (!this.isConnected || !this.clientWidth) return;
    const two = this.clientWidth >= 2 * COLUMN + GAP;
    const beside = two ? runs(this.children, (c) => c.localName === "section" && !c.classList.contains("wide") && !c.hidden) : [];
    const all = beside.flat();
    const shape = beside.map((r) => r.length).join();
    for (const c of this.children) {
      const on = all.includes(c);
      c.classList.toggle("half", on);
      if (!on) c.classList.remove("right");
      // wide enough that a row's end is far from its words (settings.js)
      c.classList.toggle("roomy", (on ? (this.clientWidth - GAP) / 2 : this.clientWidth) >= ROOMY);
    }
    if (!(this.used && shape === this.shape)) this.at = beside.flatMap((r) => sides(r.map((c) => c.offsetHeight + GAP)));
    this.shape = shape;
    all.forEach((c, i) => c.classList.toggle("right", this.at[i] === 1));
  }
}
customElements.define("c-sections", Sections);

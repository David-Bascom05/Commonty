import { Kit, el, prop } from "./dom.js";

// A bar with a word beside it: `percent` filled, `tone` (green, amber, red), `text` the word.
// `note` is said after it, as the label of what it measures
class Meter extends Kit {
  build() {
    const percent = Math.max(0, Math.min(100, Number(this.opt("percent", 0))));
    this.setAttribute("role", "meter");
    this.setAttribute("aria-valuemin", "0");
    this.setAttribute("aria-valuemax", "100");
    this.setAttribute("aria-valuenow", String(percent));
    this.setAttribute("aria-valuetext", [this.opt("text"), this.opt("note")].filter(Boolean).join(", "));
    this.className = `tone-${this.opt("tone", "green")}`;
    this.append(...[
      el("span", { className: "bar", ariaHidden: "true" }, el("i", { style: `width:${percent}%` })),
      el("b", { text: this.opt("text", "") }),
      this.opt("note") ? el("span", { className: "note", text: ` · ${this.opt("note")}` }) : null].filter(Boolean));
  }
}
prop(Meter, "percent", "tone", "text", "note");
customElements.define("c-meter", Meter);

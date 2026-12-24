import { Kit, el, prop } from "./dom.js";

// A bar with a word beside it: `percent` filled, `tone` (green, amber, red), `text` the word.
// `note` is said after it, as the label of what it measures
class Meter extends Kit {
  build() {
    const percent = Math.max(0, Math.min(100, Number(this.opt("percent", 0))));
    this.role = "meter";
    this.ariaValueMin = "0";
    this.ariaValueMax = "100";
    this.ariaValueNow = String(percent);
    this.ariaValueText = [this.opt("text"), this.opt("note")].filter(Boolean).join(", ");
    this.className = `tone-${this.opt("tone", "green")}`;
    this.append(...[
      el("span", { className: "bar", ariaHidden: "true" }, el("i", { style: `width:${percent}%` })),
      el("b", { text: this.opt("text", "") }),
      this.opt("note") ? el("span", { className: "note", text: ` · ${this.opt("note")}` }) : null].filter(Boolean));
  }
}
prop(Meter, "percent", "tone", "text", "note");
customElements.define("c-meter", Meter);

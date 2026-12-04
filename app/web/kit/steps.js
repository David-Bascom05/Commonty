import { Kit, el, prop } from "./dom.js";

class Steps extends Kit {
  build() {
    const step = Number(this.opt("step", 1));
    const of = Number(this.opt("of", 4));
    const bars = Array.from({ length: of }, (_, i) => el("span", { className: i < step ? "bar done" : "bar" }));
    this.append(el("div", { className: "bars" }, bars), el("span", { className: "count", text: `Step ${step} of ${of}` }));
  }
}
prop(Steps, "step", "of");
customElements.define("c-steps", Steps);

import { Kit, el, prop } from "./dom.js";

// A countdown: a ring that empties and the seconds `left` of `period` beside it (a one-time code's
// life). Set `left` each second; nothing here keeps time
class Ring extends Kit {
  build() {
    const period = Math.max(1, Number(this.opt("period", 30)));
    const left = Math.max(0, Math.min(period, Number(this.opt("left", period))));
    this.setAttribute("role", "timer");
    this.ariaLabel = `${left} seconds left`;
    this.append(el("span", { className: "ring", style: `--p:${(left / period) * 100}%`, ariaHidden: "true" }), el("span", { className: "secs", text: `${left} s` }));
  }
}
prop(Ring, "left", "period");
customElements.define("c-ring", Ring);

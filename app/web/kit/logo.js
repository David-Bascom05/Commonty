import { Kit, el, prop } from "./dom.js";

class Logo extends Kit {
  build() {
    this.classList.toggle("light", this.opt("tone", "dark") === "light");
    this.append(el("span", { className: "mark", ariaHidden: "true" }), el("span", { text: "Commonty" }));
  }
}
prop(Logo, "tone");
customElements.define("c-logo", Logo);

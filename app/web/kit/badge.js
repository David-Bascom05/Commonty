import { Kit, prop } from "./dom.js";

// tone: green (default), blue, amber, grey, red
class Badge extends Kit {
  build() {
    if (this._text === undefined && !this.hasAttribute("text")) this._text = this.textContent.trim();
    this.classList.remove("blue", "amber", "grey", "red");
    const tone = this.opt("tone", "green");
    if (tone !== "green") this.classList.add(tone);
    this.textContent = this.opt("text", "");
  }
}
prop(Badge, "text", "tone");
customElements.define("c-badge", Badge);

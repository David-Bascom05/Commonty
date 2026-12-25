import { Kit, icon, prop } from "./dom.js";

// tone: green (default), blue, amber, grey, red; `icon`: a kit icon before the text
class Badge extends Kit {
  build() {
    if (this._text === undefined && !this.hasAttribute("text")) this._text = this.textContent.trim();
    this.classList.remove("blue", "amber", "grey", "red");
    const tone = this.opt("tone", "green");
    if (tone !== "green") this.classList.add(tone);
    this.textContent = "";
    if (this.opt("icon")) this.append(icon(this.opt("icon"), 12));
    this.append(this.opt("text", ""));
  }
}
prop(Badge, "text", "tone", "icon");
customElements.define("c-badge", Badge);

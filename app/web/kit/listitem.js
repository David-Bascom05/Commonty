import { Kit, el, prop } from "./dom.js";
import { tileTone } from "./strength.js";

// One entry of a list you pick from: a tile with the name's first letter, a title and a line under it,
// and a badge at its end (`tone`: its colour). `selected` is the picked one (filled, with a mark at its edge); picking
// fires "pick". A list of them is `role="listbox"`, arrow keys moving along it (the page's own)
class ListItem extends Kit {
  build() {
    this.role = "option";
    this.tabIndex = 0;
    this.ariaSelected = String(Boolean(this.opt("selected", false)) && this.opt("selected") !== "false");
    const title = this.opt("title", "");
    this.append(...[
      el("span", { className: `tile t${tileTone(title)}`, text: [...(title || "?")][0].toUpperCase(), ariaHidden: "true" }),
      el("span", { className: "lines" }, el("span", { className: "title", text: title }), el("span", { className: "meta", text: this.opt("meta", "") })),
      this.opt("badge") ? el("c-badge", { text: this.opt("badge"), tone: this.opt("tone", "green") }) : null].filter(Boolean));
    if (this.picks) return;
    this.picks = true;
    const pick = () => this.dispatchEvent(new CustomEvent("pick", { bubbles: true }));
    this.addEventListener("click", pick);
    this.addEventListener("keydown", (e) => {
      if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick(); }
    });
  }
}
prop(ListItem, "title", "meta", "badge", "tone", "selected");
customElements.define("c-listitem", ListItem);

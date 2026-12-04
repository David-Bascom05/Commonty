import { Kit, el, prop } from "./dom.js";

// tabs: [{ key, label }]; `active` is a key; picking one fires "change"
class Tabs extends Kit {
  build() {
    this.role = "tablist";
    for (const t of this._tabs ?? []) {
      this.append(el("button", {
        type: "button", role: "tab", text: t.label, ariaSelected: String(t.key === this._active),
        onclick: () => {
          this.active = t.key;
          this.dispatchEvent(new CustomEvent("change", { detail: t.key }));
        },
      }));
    }
  }
}
prop(Tabs, "tabs", "active");
customElements.define("c-tabs", Tabs);

import { Kit, el, icon, prop } from "./dom.js";

// tabs: [{ key, label, icon }], the icon its name in the kit if it has one; `active` is a key; picking one fires "change"
class Tabs extends Kit {
  build() {
    this.role = "tablist";
    for (const t of this._tabs ?? []) {
      this.append(el("button", {
        type: "button", role: "tab", ariaSelected: String(t.key === this._active),
        onclick: () => {
          this.active = t.key;
          this.dispatchEvent(new CustomEvent("change", { detail: t.key }));
        },
      }, ...(t.icon ? [icon(t.icon, 18)] : []), t.label));
    }
  }
}
prop(Tabs, "tabs", "active");
customElements.define("c-tabs", Tabs);

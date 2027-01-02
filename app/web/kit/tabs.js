import { Kit, el, icon, link, prop } from "./dom.js";

// tabs: [{ key, label, icon, only, href }], the icon its name in the kit if it
// has one, `only` it seen and the label its tooltip; `active` is a key; picking one fires "change", or with an address is a
// link to it ("go", dom.js link)
class Tabs extends Kit {
  build() {
    this.role = "tablist";
    for (const t of this._tabs ?? []) {
      if (t.href) {
        this.append(link(t.href, { role: "tab", text: t.label, ariaSelected: String(t.key === this._active) }));
        continue;
      }
      this.append(el("button", {
        type: "button", role: "tab", title: t.only ? t.label : "", ariaSelected: String(t.key === this._active),
        onclick: () => {
          this.active = t.key;
          // a row that is moved sideways shows the one picked whole
          this.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ inline: "center", block: "nearest" });
          this.dispatchEvent(new CustomEvent("change", { detail: t.key }));
        },
      }, ...(t.icon ? [icon(t.icon, 18)] : []), t.only ? el("span", { className: "sr", text: t.label }) : t.label));
    }
  }
}
prop(Tabs, "tabs", "active");
customElements.define("c-tabs", Tabs);

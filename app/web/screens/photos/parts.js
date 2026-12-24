// Parts the albums screens need that the kit does not have yet, in the
// kit's form so they can move there; each goes when the kit's own lands
"use strict";

import { Kit, el, icon, prop } from "../../kit/dom.js";

// a square button with an icon alone; `label` names it. variant: secondary
// (default), primary
class IconButton extends Kit {
  build() {
    const label = this.opt("label", "");
    this.classList.toggle("primary", this.opt("variant") === "primary");
    this.button = el("button", { type: "button", ariaLabel: label, title: label, disabled: Boolean(this._disabled) }, icon(this.opt("icon"), 18));
    this.replaceChildren(this.button);
  }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; if (this.button) this.button.disabled = Boolean(v); }
}
prop(IconButton, "label", "icon", "variant");

// a button that opens a short list: options [{ value, label, disabled }].
// With `icon` it is a list of things to do; without, it shows the picked
// `value`. Picking one fires "change" (detail: its value)
class Menu extends Kit {
  build() {
    const options = this._options ?? [];
    const label = this.opt("label", "");
    const acts = this.opt("icon");
    const open = el("button", { type: "button", className: acts ? "icon-only" : "", ariaLabel: label, title: label, ariaHasPopup: "menu", ariaExpanded: "false" },
      ...(acts ? [icon(acts, 18)] : [el("span", { text: options.find((o) => o.value === this._value)?.label ?? "" }), icon("down", 14)]));
    const list = el("div", { className: "list", role: "menu", hidden: true });
    const items = () => [...list.querySelectorAll("button:not(:disabled)")];
    const away = (e) => { if (!this.contains(e.target)) shut(); };
    const shut = () => {
      list.hidden = true;
      open.ariaExpanded = "false";
      document.removeEventListener("pointerdown", away, true);
    };
    open.addEventListener("click", () => {
      if (!list.hidden) return shut();
      list.replaceChildren(...(this._options ?? []).map((o) => el("button", { type: "button", role: acts ? "menuitem" : "menuitemradio",
        ariaChecked: acts ? undefined : String(o.value === this._value), disabled: Boolean(o.disabled), text: o.label, onclick: () => {
          shut();
          open.focus();
          if (!acts) { this._value = o.value; open.firstChild.textContent = o.label; }
          this.dispatchEvent(new CustomEvent("change", { detail: o.value }));
        } })));
      list.hidden = false;
      open.ariaExpanded = "true";
      document.addEventListener("pointerdown", away, true);
      items()[0]?.focus();
    });
    this.onkeydown = (e) => {
      if (list.hidden) return;
      if (e.key === "Escape") { e.stopPropagation(); shut(); open.focus(); }
      const all = items(), i = all.indexOf(document.activeElement);
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        all[(i + (e.key === "ArrowDown" ? 1 : all.length - 1)) % all.length]?.focus();
      }
    };
    this.replaceChildren(open, list);
  }
}
prop(Menu, "label", "icon", "options", "value");

// a field that reads as the words it holds until it is typed in; `label`
// names it. "change" fires when it is left changed or Enter is pressed
class InlineField extends Kit {
  build() {
    this.input = el("input", { ariaLabel: this.opt("label", ""), placeholder: this.opt("placeholder", ""), maxLength: 500,
      autocomplete: "off", value: this._value ?? "",
      onkeydown: (e) => { if (e.key === "Enter") this.input.blur(); } });
    this.replaceChildren(this.input);
  }
  get value() { return this.input ? this.input.value : (this._value ?? ""); }
  set value(v) { this._value = v; if (this.input) this.input.value = v; }
  focus() { this.input?.focus(); }
  select() { this.input?.select(); }
}
prop(InlineField, "label", "placeholder");

for (const [name, cls] of [["c-icon-button", IconButton], ["c-menu", Menu], ["c-inline-field", InlineField]]) {
  if (!customElements.get(name)) customElements.define(name, cls);
}

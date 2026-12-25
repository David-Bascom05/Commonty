import { Kit, el, prop } from "./dom.js";

// Choice cards, one picked: options [{ value, label, line, tag, tone,
// disabled }], `value` the picked one, `cols` cards a row. Picking one fires
// "change" (detail: its value)
let groups = 0;

class Choice extends Kit {
  build() {
    this.group ??= `choice-${++groups}`;
    this.role = "radiogroup";
    this.style.setProperty("--cols", String(this.opt("cols", 2)));
    for (const o of this._options ?? []) {
      const input = el("input", {
        type: "radio", name: this.group, value: o.value, checked: o.value === this._value, disabled: Boolean(o.disabled),
        onchange: (e) => {
          e.stopPropagation();
          this._value = o.value;
          for (const l of this.querySelectorAll("label.opt")) l.classList.toggle("on", l.querySelector("input").checked);
          this.dispatchEvent(new CustomEvent("change", { detail: o.value }));
        },
      });
      const title = el("span", { className: "label" }, o.label);
      if (o.tag) title.append(el("c-badge", { text: o.tag, tone: o.tone ?? "grey" }));
      this.append(el("label", { className: `opt${o.value === this._value ? " on" : ""}${o.disabled ? " off" : ""}` },
        input, el("span", { className: "words" }, title, o.line ? el("span", { className: "line", text: o.line }) : null)));
    }
  }
}
prop(Choice, "options", "value", "cols");
customElements.define("c-choice", Choice);

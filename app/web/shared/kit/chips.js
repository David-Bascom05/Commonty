import { Kit, el, icon, prop } from "./dom.js";

// Names picked one by one: each a chip with its own remove, and a field to
// add one (Enter or a comma). `value` is the names picked; "change" fires
// when they change

class Chips extends Kit {
  build() {
    this._picked ??= [];
    this.input = el("input", {
      ariaLabel: this.opt("label", "") || this.opt("placeholder", ""), placeholder: this.opt("placeholder", ""), autocomplete: "off", spellcheck: false,
      onkeydown: (e) => {
        if (e.key === "Enter" || e.key === ",") { e.preventDefault(); this.commit(); }
        else if (e.key === "Backspace" && !this.input.value && this._picked.length) this.drop(this._picked.length - 1);
      },
      onchange: (e) => e.stopPropagation(),
    });
    const chips = this._picked.map((n, i) => el("span", { className: "chip" }, n,
      el("button", { type: "button", ariaLabel: `Remove ${n}`, onclick: (e) => { e.preventDefault(); this.drop(i); } }, icon("x", 14))));
    // not a <label>: a click in it would press the first chip's remove
    this.append(el("div", { className: "wrap" }, el("span", { className: "label", text: this.opt("label", "") }),
      el("span", { className: "box", onclick: (e) => { if (e.target === e.currentTarget) this.input.focus(); } }, ...chips, this.input)));
  }
  // what is typed and not yet a chip becomes one
  commit() {
    const n = this.input.value.trim().replace(/,+$/u, "");
    this.input.value = "";
    if (!n || this._picked.includes(n)) return;
    this.set([...this._picked, n]);
  }
  drop(i) { this.set(this._picked.filter((_, j) => j !== i)); }
  set(names) {
    this._picked = names;
    this.rebuild();
    this.input.focus();
    this.dispatchEvent(new CustomEvent("change", { detail: names }));
  }
  get value() { return [...(this._picked ?? [])]; }
  set value(v) { this._picked = [...v]; this.rebuild(); }
}
prop(Chips, "label", "placeholder");
customElements.define("c-chips", Chips);

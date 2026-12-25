import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// A search field: `label` (said, and shown until something is typed),
// `value`, `size` small, `wait` ms to rest after a key before it fires.
// Fires "input" (detail: the text, trimmed) and "enter"; Esc and its x empty it
adopt("search", `
c-search { display: block; width: 280px; max-width: 100%; }
c-search .box { display: flex; align-items: center; gap: 10px; height: 40px; padding: 0 4px 0 12px; border: 1px solid var(--edge); border-radius: var(--r); background: var(--paper); color: var(--ink-3); cursor: text; }
c-search.small .box { height: 36px; border-radius: var(--r-sm); }
c-search .box:hover { border-color: var(--ink-off); }
c-search .box:focus-within { border-color: var(--focus); outline: 1px solid var(--focus); }
c-search input { flex: 1; min-width: 0; height: 100%; padding: 0; border: 0; outline: 0; background: none; color: var(--ink); font: var(--t) var(--sans); -webkit-appearance: none; appearance: none; }
c-search input:focus-visible { outline: 0; }
c-search input::placeholder { color: var(--ink-4); opacity: 1; }
c-search input::-webkit-search-cancel-button { display: none; }
c-search button { display: grid; place-items: center; width: 30px; height: 30px; padding: 0; border: 0; border-radius: var(--r-sm); background: none; color: var(--ink-3); cursor: pointer; }
c-search button:hover { background: var(--panel); color: var(--ink); }
c-search .box:has(input:disabled) { opacity: .5; }
@media (pointer: coarse) { c-search .box, c-search.small .box { height: 44px; } c-search button { width: 40px; height: 40px; } }
`);

class Search extends Kit {
  build() {
    this.classList.toggle("small", this.opt("size") === "small");
    const label = this.opt("label", "Search");
    this.input = el("input", { type: "search", ariaLabel: label, placeholder: label, autocomplete: "off", spellcheck: false, disabled: Boolean(this._disabled),
      onchange: (e) => e.stopPropagation(),
      oninput: (e) => {
        e.stopPropagation();
        this.clear.hidden = !this.input.value;
        clearTimeout(this.timer);
        const wait = Number(this.opt("wait", 0));
        if (wait) this.timer = setTimeout(() => this.tell(), wait); else this.tell();
      },
      onkeydown: (e) => {
        if (e.key === "Enter") { clearTimeout(this.timer); this.tell("enter"); }
        if (e.key === "Escape" && this.input.value) { e.preventDefault(); e.stopPropagation(); this.empty(); }
      } });
    this.input.value = this._value ?? this.opt("value", "");
    this.clear = el("button", { type: "button", ariaLabel: "Clear", hidden: !this.input.value, onclick: () => this.empty() }, icon("x", 14));
    this.append(el("span", { className: "box", onclick: (e) => { if (e.target !== this.input) this.input.focus(); } }, icon("search", 16), this.input, this.clear));
  }
  // what is typed stays through a change to the rest (dom.js, update)
  hold() { if (this.input) this._value = this.input.value; }
  tell(kind = "input") { this.dispatchEvent(new CustomEvent(kind, { detail: this.value.trim() })); }
  empty() { clearTimeout(this.timer); this.value = ""; this.input.focus(); this.tell(); }
  get value() { return this.input ? this.input.value : (this._value ?? ""); }
  set value(v) { this._value = v; if (this.input) { this.input.value = v; this.clear.hidden = !v; } }
  focus(o) { this.input?.focus(o); }
}
prop(Search, "label", "size", "wait", "disabled");
customElements.define("c-search", Search);

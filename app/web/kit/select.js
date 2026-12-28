import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// One of a list: `options` [{ value, label, disabled, icon, mark, hint }], or
// [{ title, options }] for groups; `value`; `label`, said alone and not shown
// with `bare`; `line`: a word of help over it; `size` small; `icon` before
// what is picked, or the picked one's own; `compact`: that symbol alone, what
// it stands for in its tooltip. Fires "change" (detail: the value).
// It is the system's own control, for the keyboard, a form and a screen
// reader, and opens the kit's list (picker.js); on a touch screen the system's
adopt("select", `
c-select { display: block; width: 100%; }
c-select.bare { display: inline-block; width: auto; max-width: 100%; }
c-select label { display: flex; flex-direction: column; gap: 6px; }
c-select .label { font-size: var(--t-sm); font-weight: 600; }
c-select .line { font-size: var(--t-sm); color: var(--ink-3); }
c-select .box { position: relative; display: block; }
c-select select { -webkit-appearance: none; appearance: none; width: 100%; height: 46px; padding: 0 38px 0 14px; border: 1px solid var(--edge); border-radius: var(--r);
  background: var(--paper); color: var(--ink); font: var(--t) var(--sans); text-overflow: ellipsis; cursor: pointer; }
c-select.small select { height: 36px; padding: 0 32px 0 12px; border-radius: var(--r-sm); font: 600 var(--t-sm) var(--sans); }
c-select select:hover, c-select.open select { background: var(--panel); }
c-select .box > .face { left: 13px; right: auto; width: 16px; height: 16px; margin-top: -8px; }
c-select.faced select { padding-left: 38px; } c-select.small .face { left: 11px; } c-select.small.faced select { padding-left: 34px; }
c-select.compact { width: auto; } c-select.compact .box { width: 32px; }
c-select.compact select { width: 32px; height: 32px; padding: 0; border-color: transparent; background: none; color: transparent; }
c-select.compact select:hover, c-select.compact.open select { background: var(--picked); }
c-select.compact .box > .face { left: 8px; } c-select.compact .i-down { display: none; }
c-select select:disabled { opacity: .5; cursor: default; }
c-select .box > .icon { position: absolute; right: 12px; top: 50%; width: 14px; height: 14px; margin-top: -7px; pointer-events: none; color: var(--ink-3); }
c-select option, c-select optgroup { background: #fff; color: #1A1F1C; }
`);

class Select extends Kit {
  build() {
    const compact = Boolean(this.opt("compact", false)), bare = compact || Boolean(this.opt("bare", false)), label = this.opt("label", "");
    this.classList.toggle("bare", bare);
    this.classList.toggle("compact", compact);
    this.classList.toggle("small", this.opt("size") === "small");
    const one = (o) => el("option", { value: o.value, text: o.label ?? o.value, disabled: Boolean(o.disabled) });
    this.select = el("select", { disabled: Boolean(this._disabled), onchange: (e) => {
      e.stopPropagation();
      this._value = this.select.value;
      this.face();
      this.dispatchEvent(new CustomEvent("change", { detail: this._value }));
    } }, (this._options ?? []).map((o) => (o.options ? el("optgroup", { label: o.title }, o.options.map(one)) : one(o))));
    if (this._value !== undefined) this.select.value = this._value;
    if (bare) this.select.ariaLabel = label;
    const line = this.opt("line"), box = el("span", { className: "box" }, this.select, icon("down"));
    this.box = box;
    this.select.addEventListener("mousedown", (e) => { if (!e.button && this.list()) { e.preventDefault(); this.select.focus({ preventScroll: true }); } });
    this.select.addEventListener("keydown", (e) => {
      if (!["Enter", " ", "ArrowDown", "ArrowUp"].includes(e.key) || e.ctrlKey || e.metaKey || !this.list()) return;
      e.preventDefault();
      e.stopPropagation();
    });
    this.face();
    this.append(bare ? box : el("label", {}, el("span", { className: "label", text: label }), line ? el("span", { className: "line", text: line }) : null, box));
  }
  // the symbol of what is picked
  face() {
    const o = (this._options ?? []).flatMap((x) => x.options ?? [x]).find((x) => String(x.value) === this.select.value), name = o?.icon ?? this.opt("icon");
    this.box.querySelector(".face")?.remove();
    this.classList.toggle("faced", Boolean(name));
    if (name) { const i = icon(name); i.classList.add("face"); this.box.append(i); }
    if (this.classList.contains("compact")) this.select.title = `${this.opt("label", "")}: ${o?.label ?? o?.value ?? ""}`;
  }
  // the kit's list at it; false where the system's is the better one
  list() {
    if (matchMedia("(pointer: coarse)").matches) return false;
    const s = this.select, all = (this._options ?? []).flatMap((o) => (o.options ? o.options.map((x) => ({ ...x, group: o.title })) : [o]))
      .map((o) => ({ ...o, value: String(o.value), label: o.label ?? String(o.value) }));
    import("./picker.js").then(({ picker }) => {
      if (!s.isConnected || s.disabled) return;
      this.classList.toggle("open", Boolean(picker(s, { label: this.opt("label", ""), items: all, value: s.value, brief: all.length <= 9, wide: this.classList.contains("compact") ? 0 : s.offsetWidth, gap: 4,
        find: () => (this.isConnected ? this.select : null), onclose: () => this.classList.remove("open"),
        onpick: (v) => {
          if (v === this.select.value) return;
          this.select.value = v;
          this.select.dispatchEvent(new Event("change", { bubbles: true }));
        } })));
    });
    return true;
  }
  get value() { return this.select ? this.select.value : this._value; }
  set value(v) { this._value = v; if (this.select) { this.select.value = v; this.face(); } }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; if (this.select) this.select.disabled = Boolean(v); }
  focus(o) { this.select?.focus(o); }
}
prop(Select, "options", "label", "bare", "size", "line", "icon", "compact");
customElements.define("c-select", Select);

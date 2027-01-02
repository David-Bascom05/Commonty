import { Kit, el, prop } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";

// The named colours of words and of what is behind them. A name is what is
// kept, never a colour, so each place gives it its own tone: `t-red` on an
// element for its words, `bg-red` for behind them.
// c-tones picks one: `label`, `kind` "words" or "behind", `value` a name or ""
// for none. Fires "change" (detail: the name, or "")
export const TONES = [["grey", "Grey", "#5B635E", "#E8EBE9"], ["brown", "Brown", "#7A5239", "#F0E6DE"], ["orange", "Orange", "#A8500F", "#FBE6D3"],
  ["yellow", "Yellow", "#80610A", "#FAF0C8"], ["green", "Green", "#1F6B4A", "#DDF0E6"], ["blue", "Blue", "#1F5A96", "#DCEAF8"],
  ["purple", "Purple", "#6A4397", "#EBE1F6"], ["pink", "Pink", "#A0366F", "#F9E0EC"], ["red", "Red", "#A83232", "#F9DEDC"]];

adopt("tones", `
${TONES.map(([k, , words, behind]) => `.t-${k} { color: ${words}; } .bg-${k} { --behind: ${behind}; background: ${behind}; }`).join(" ")}
c-tones { display: flex; flex-direction: column; gap: 6px; }
c-tones .name { font: 700 var(--t-xs) var(--sans); color: var(--ink-3); }
c-tones .set { display: grid; grid-template-columns: repeat(5, 36px); gap: 4px; }
c-tones button { width: 36px; height: 36px; padding: 0; border: 1px solid var(--line); border-radius: var(--r-sm); font: 700 var(--t) var(--sans); cursor: pointer; }
c-tones button:not([class]) { background: var(--paper); color: var(--ink); }
c-tones .words button { background: var(--paper); }
c-tones button:hover { border-color: var(--ink-3); }
c-tones button[aria-pressed="true"] { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); }
@media (pointer: coarse) { c-tones .set { grid-template-columns: repeat(5, 44px); } c-tones button { width: 44px; height: 44px; } }
@media (forced-colors: active) { c-tones button { forced-color-adjust: none; } }
`);

class Tones extends Kit {
  build() {
    const behind = this.opt("kind", "words") === "behind", now = this.opt("value", "");
    const one = (k, name) => el("button", { type: "button", className: k ? `${behind ? "bg" : "t"}-${k}` : undefined, text: "A", title: name, ariaLabel: name, ariaPressed: String(k === now),
      onclick: () => this.dispatchEvent(new CustomEvent("change", { detail: k })) });
    this.append(el("span", { className: "name", text: this.opt("label", "Colour") }),
      el("div", { className: `set ${behind ? "behind" : "words"}`, role: "group", ariaLabel: this.opt("label", "Colour") }, one("", "None"), ...TONES.map(([k, name]) => one(k, name))));
  }
}
prop(Tones, "label", "kind", "value");
customElements.define("c-tones", Tones);

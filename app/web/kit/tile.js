import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// c-card: a white card, for anything. c-tile: a picture (or an icon) with a
// name under it, pressed as one button: `src`, `icon`, `title`, `line`,
// `badge` { text, tone }, `ratio` the picture's shape ("2 / 3"), `selected`
// true or false makes it one that stays picked, `disabled`. Its picture is
// asked for only near the window
adopt("tile", `
c-card { display: block; background: var(--paper); border: 1px solid var(--line); border-radius: var(--r-lg); overflow: hidden; }
c-tile { display: block; min-width: 0; }
c-tile button { display: flex; flex-direction: column; gap: 2px; width: 100%; padding: 0; border: 0; background: none; color: var(--ink); font: var(--t-sm)/1.35 var(--sans); text-align: left; cursor: pointer; }
c-tile .pic { position: relative; display: grid; place-items: center; width: 100%; aspect-ratio: var(--ratio, 1); margin-bottom: 6px; overflow: hidden; border-radius: var(--r); background: var(--line-soft); color: var(--ink-4); }
c-tile .pic > .icon { width: 34px; height: 34px; }
c-tile img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; }
c-tile button:hover .pic { box-shadow: var(--shadow-pop); }
c-tile button:active .pic { opacity: .9; }
c-tile button[aria-pressed="true"] .pic { outline: 3px solid var(--accent); outline-offset: -3px; }
c-tile .tick { position: absolute; right: 8px; top: 8px; display: grid; place-items: center; width: 24px; height: 24px; border-radius: 50%; background: var(--green); color: #fff; }
c-tile c-badge { position: absolute; left: 8px; bottom: 8px; }
c-tile .title { font-weight: 600; } c-tile .line { color: var(--ink-3); }
c-tile .title, c-tile .line { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
c-tile button:disabled { opacity: .5; cursor: default; } c-tile button:disabled .pic { box-shadow: none; }
`);

class Tile extends Kit {
  build() {
    if (this._ratio) this.style.setProperty("--ratio", this._ratio);
    const title = this.opt("title", ""), line = this.opt("line"), src = this.opt("src"), on = this._selected;
    this.button = el("button", { type: "button", disabled: Boolean(this._disabled) },
      el("span", { className: "pic" }, icon(this.opt("icon", "photos")),
        src ? el("img", { alt: "", loading: "lazy", decoding: "async", src, onerror: (e) => e.target.remove() }) : null,
        this._badge ? el("c-badge", this._badge) : null, on ? el("span", { className: "tick" }, icon("check", 14)) : null),
      title ? el("span", { className: "title", text: title }) : null, line ? el("span", { className: "line", text: line }) : null);
    if (on !== undefined) this.button.ariaPressed = String(Boolean(on));
    this.append(this.button);
  }
  focus(o) { this.button?.focus(o); }
}
prop(Tile, "src", "icon", "line", "badge", "ratio", "selected", "disabled");
// `title` is every element's own, and would show as a tooltip
Object.defineProperty(Tile.prototype, "title", { get() { return this._title ?? ""; }, set(v) { this._title = v; this.rebuild(); }, configurable: true });
customElements.define("c-tile", Tile);

import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// On a phone, with `foot`, the sections are a bar at the foot of the screen:
// those with `foot` in their tab, then `acts` ([{ label, icon, onpick }], such
// as Search), then More, a menu with the rest and with `more` (a menu's
// items). The window keeps the bar's height free as --foot-h
adopt("sidenav-foot", `
:root { --foot-h: calc(56px + env(safe-area-inset-bottom, 0px)); }
c-sidenav .only-foot { display: none; }
@media (max-width: 720px) {
  c-sidenav.foot { position: fixed; inset: auto 0 0; z-index: 15; flex-direction: row; gap: 0; height: var(--foot-h); padding: 0 4px env(safe-area-inset-bottom, 0px); background: var(--paper); border: 0; border-top: 1px solid var(--line); border-radius: 0; overflow: visible; }
  c-sidenav.foot button { display: none; }
  c-sidenav.foot button.at-foot, c-sidenav.foot button.at-foot[aria-selected="true"] { display: flex; flex: 1; flex-direction: column; justify-content: center; gap: 3px; min-width: 0; min-height: 0; height: auto; padding: 0; border: 0; border-radius: 0; background: none; box-shadow: none; font: 500 var(--t-xs) var(--sans); color: var(--ink-3); text-align: center; }
  c-sidenav.foot button.at-foot:is([aria-selected="true"], .here) { font-weight: 700; color: var(--green); }
  c-sidenav.foot button.at-foot:is([aria-selected="true"], .here) .icon { color: var(--green); }
  c-sidenav.foot .label { flex: none; max-width: 100%; }
  c-sidenav.foot .i-back { display: none; }
}
`);

// a column of sections: [{ key, label, icon, note?, count?, monty? }] (`note`: small, after the label; `count`: how many are in it, said at the end; `monty`: the control id Monty may point at, `foot`: in a phone's bar, `apart`: after a line); `active` is a key; picking one
// fires "change". Arrow keys, Home and End move along it, Enter or Space picks
class SideNav extends Kit {
  connectedCallback() {
    super.connectedCallback();
    if (this.opt("foot")) document.documentElement.classList.add("foot-nav");
  }
  disconnectedCallback() {
    if (!document.querySelector("c-sidenav.foot")) document.documentElement.classList.remove("foot-nav");
  }
  build() {
    this.classList.toggle("foot", Boolean(this.opt("foot")));
    this.role = "tablist";
    this.ariaOrientation = "vertical";
    this.ariaLabel = this.opt("label", "Sections");
    const items = (this._tabs ?? []).map((t) => el("button", {
      type: "button", role: "tab", ariaSelected: String(t.key === this._active), ariaLabel: t.note ? `${t.label}, ${t.note}` : null,
      className: [t.foot ? "at-foot" : "", t.apart ? "apart" : ""].filter(Boolean).join(" "),
      tabIndex: t.key === this._active ? 0 : -1, dataset: { key: t.key, ...(t.monty ? { monty: t.monty } : {}) },
      onclick: () => {
        this.active = t.key;
        this.dispatchEvent(new CustomEvent("change", { detail: t.key }));
      },
    }, ...[t.icon ? icon(t.icon) : null, el("span", { className: "label", text: t.label, title: t.label }), t.note ? el("span", { className: "note", text: t.note }) : null, t.count !== undefined ? el("span", { className: "count", text: String(t.count), ariaLabel: `${t.count}` }) : null, icon("back", 16)].filter(Boolean)));
    if (items.length && !items.some((b) => b.tabIndex === 0)) items[0].tabIndex = 0;
    this.items = items;
    this.append(...items);
    if (this.classList.contains("foot")) this.append(...this.ends());
    if (this.keys) return;
    this.keys = true;
    this.addEventListener("keydown", (e) => {
      const { items } = this;
      const at = items.indexOf(document.activeElement);
      if (at < 0) return;
      const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      const next = items[(to + items.length) % items.length];
      for (const b of items) b.tabIndex = b === next ? 0 : -1;
      next.focus();
    });
  }
  // what stands in the phone's bar alone
  ends() {
    const b = (label, name, onclick) => el("button", { type: "button", className: "at-foot only-foot", onclick }, icon(name), el("span", { className: "label", text: label }));
    const rest = this._tabs.filter((t) => !t.foot);
    const more = b("More", "more", async () => {
      const { menu } = await import("./menu.js");
      menu(more, [...rest.map((t) => ({ label: t.label, icon: t.icon, onpick: () => this.items[this._tabs.indexOf(t)].click() })), ...(this._more ?? [])], { label: "More" });
    });
    more.ariaHasPopup = "menu";
    more.classList.toggle("here", rest.some((t) => t.key === this._active));
    return [...(this._acts ?? []).map((a) => b(a.label, a.icon, a.onpick)), more];
  }
  // the picked section's button, focused again after the page is drawn anew
  focusActive(how) {
    this.querySelector('[aria-selected="true"]')?.focus(how);
  }
}
prop(SideNav, "tabs", "active", "label", "foot", "acts", "more");
customElements.define("c-sidenav", SideNav);

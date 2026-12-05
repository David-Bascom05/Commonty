import { Kit, el, icon, prop } from "./dom.js";

// The navy bar on every app screen: the logo and the service's name (home),
// "Search everything" (not on Home), and the person's initial with a menu.
// `placeholder`: the search's own words ("Search code and repositories");
// `me: false`: no initial and no menu, as on a public web page.
// `spaces`: { list: [{ id, title, colour }], current } for the space
// switcher (docs/design/app.md, Spaces); without it the bar is as before.
// Fires: home, search (detail: the text), settings, lock, space (detail: an id)
class Header extends Kit {
  build() {
    this.classList.remove("searching");
    const fire = (name, detail) => this.dispatchEvent(new CustomEvent(name, { detail }));
    const service = this.opt("service", "Commonty");
    const home = el("button", { type: "button", className: "home", ariaLabel: `${service}: go home`, onclick: () => fire("home") },
      el("span", { className: "mark", ariaHidden: "true" }), icon("back", 22), el("span", { text: service }));
    home.querySelector(".i-back").classList.add("back");
    const left = this.switcher(home, service, fire);
    const words = this.opt("placeholder") || "Search everything";
    this.searchField = el("input", { type: "search", ariaLabel: words, placeholder: words, autocomplete: "off",
      value: this._query ?? "",
      onkeydown: (e) => {
        if (e.key === "Enter" && this.searchField.value.trim()) fire("search", this.searchField.value.trim());
        if (e.key === "Escape") this.classList.remove("searching");
      } });
    const mid = el("span", { className: "mid" }, el("label", { className: "search" }, icon("search", 16), this.searchField));
    const searchOpen = el("button", { type: "button", className: "search-open", ariaLabel: "Search",
      onclick: () => {
        if (this.classList.contains("no-search")) { fire("search", ""); return; }
        this.classList.add("searching");
        this.searchField.focus();
      } }, icon("search", 22));
    const item = (label, name) => el("button", { type: "button", role: "menuitem", text: label, onclick: () => { this.close(); fire(name); } });
    this.menu = el("div", { role: "menu", hidden: true }, item("Settings", "settings"), item("Lock", "lock"));
    this.meButton = el("button", { type: "button", className: "me", ariaLabel: this.opt("name", "Account"), ariaHasPopup: "menu", ariaExpanded: "false",
      text: (this.opt("name", "") || "?").slice(0, 1).toUpperCase(),
      onclick: () => (this.menu.hidden ? this.open() : this.close()) });
    const me = this.opt("me", true) !== false && this.opt("me") !== "false";
    this.meButton.hidden = !me;
    this.append(left, mid, el("span", { className: "end" }, searchOpen, me ? this.meButton : null, me ? this.menu : null));
    this.classList.toggle("no-search", this.opt("search", true) === false);
    mid.hidden = this.opt("search", true) === false;
    this.classList.toggle("sub", Boolean(this.opt("sub", false)));
    if (!this.listening) {
      this.listening = true;
      document.addEventListener("pointerdown", (e) => { if (!this.contains(e.target)) { this.close(); this.closeSpaces(); } });
      document.addEventListener("keydown", (e) => { if (e.key === "Escape") { this.close(); this.closeSpaces(); } });
    }
  }
  // the space switcher: the current space, and a menu of every one
  switcher(home, service, fire) {
    const sp = this._spaces;
    this.classList.toggle("spaced", Boolean(sp));
    this.spaceMenu = null;
    if (!sp) return home;
    const square = (s) => el("span", { className: `sq ${s.colour}`, text: s.title.slice(0, 1).toUpperCase(), ariaHidden: "true" });
    const at = sp.list.find((s) => s.id === sp.current) ?? sp.list[0];
    this.spaceMenu = el("div", { role: "menu", className: "spaces", ariaLabel: "Spaces", hidden: true },
      ...sp.list.map((s) => el("button", {
        type: "button", role: "menuitemradio", ariaChecked: String(s === at),
        onclick: () => { this.closeSpaces(); if (s !== at) fire("space", s.id); },
      }, square(s), el("span", { className: "sname", text: s.title }), s === at ? icon("check", 16) : null)));
    this.spaceButton = el("button", { type: "button", className: "space", ariaHasPopup: "menu", ariaExpanded: "false", ariaLabel: `Space: ${at.title}`,
      onclick: () => (this.spaceMenu.hidden ? this.openSpaces() : this.closeSpaces()) },
    square(at), el("span", { className: "sname", text: at.title }), icon("down", 14));
    home.lastChild.hidden = true;
    return el("span", { className: "left" }, home, this.spaceButton,
      el("span", { className: "slash", text: "/", ariaHidden: "true" }), el("span", { className: "svc", text: service }), this.spaceMenu);
  }
  openSpaces() {
    this.close();
    this.spaceMenu.hidden = false;
    this.spaceButton.ariaExpanded = "true";
    this.spaceMenu.querySelector("[aria-checked=true]")?.focus();
  }
  closeSpaces() {
    if (!this.spaceMenu || this.spaceMenu.hidden) return;
    this.spaceMenu.hidden = true;
    this.spaceButton.ariaExpanded = "false";
  }
  open() {
    this.closeSpaces();
    this.menu.hidden = false;
    this.meButton.ariaExpanded = "true";
    this.menu.querySelector("button").focus();
  }
  close() {
    if (!this.menu || this.menu.hidden) return;
    this.menu.hidden = true;
    this.meButton.ariaExpanded = "false";
  }
}
prop(Header, "service", "search", "name", "sub", "query", "placeholder", "me", "spaces");
customElements.define("c-header", Header);

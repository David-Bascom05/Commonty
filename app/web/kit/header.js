import { Kit, el, icon, prop } from "./dom.js";

// The navy bar on every app screen: the logo and the service's name (home),
// "Search everything" (not on Home), and the person's initial with a menu.
// Fires: home, search (detail: the text), settings, lock
class Header extends Kit {
  build() {
    this.classList.remove("searching");
    const fire = (name, detail) => this.dispatchEvent(new CustomEvent(name, { detail }));
    const service = this.opt("service", "Commonty");
    const home = el("button", { type: "button", className: "home", ariaLabel: `${service}: go home`, onclick: () => fire("home") },
      el("span", { className: "mark", ariaHidden: "true" }), icon("back", 22), el("span", { text: service }));
    home.querySelector(".i-back").classList.add("back");
    this.searchField = el("input", { type: "search", ariaLabel: "Search everything", placeholder: "Search everything", autocomplete: "off",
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
    this.me = el("button", { type: "button", className: "me", ariaLabel: this.opt("name", "Account"), ariaHasPopup: "menu", ariaExpanded: "false",
      text: (this.opt("name", "") || "?").slice(0, 1).toUpperCase(),
      onclick: () => (this.menu.hidden ? this.open() : this.close()) });
    this.append(home, mid, el("span", { className: "end" }, searchOpen, this.me, this.menu));
    this.classList.toggle("no-search", this.opt("search", true) === false);
    mid.hidden = this.opt("search", true) === false;
    this.classList.toggle("sub", Boolean(this.opt("sub", false)));
    if (!this.listening) {
      this.listening = true;
      document.addEventListener("pointerdown", (e) => { if (!this.contains(e.target)) this.close(); });
      document.addEventListener("keydown", (e) => { if (e.key === "Escape") this.close(); });
    }
  }
  open() {
    this.menu.hidden = false;
    this.me.ariaExpanded = "true";
    this.menu.querySelector("button").focus();
  }
  close() {
    if (!this.menu || this.menu.hidden) return;
    this.menu.hidden = true;
    this.me.ariaExpanded = "false";
  }
}
prop(Header, "service", "search", "name", "sub", "query");
customElements.define("c-header", Header);

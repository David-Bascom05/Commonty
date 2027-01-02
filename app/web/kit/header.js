import { Kit, el, icon, prop } from "./dom.js";

// The navy bar on every app screen: the logo and the service's name (home),
// "Search" (not on Home), and the person's initial with a menu.
// `placeholder`: the search's own words ("Search code and repositories");
// `chips`: [{ label }], what the search is narrowed to, before the words
// (docs/design/search.md, One search): one pressed, or Backspace before the
// first letter for the last, is taken off (fires chipoff, detail: its place)
// `stays`: on a phone the field is there without a press, as on the results
// `monty`: the control Monty points at as this screen's search (kit/monty.js):
// its box, and on a phone the button that opens it;
// `me: false`: no initial and no menu, as on a public web page.
// `spaces`: { list: [{ id, title, kind, colour }], current } for the space
// switcher (docs/design/app.md, Spaces): a pill beside the person's initial,
// its menu the person's own space, then families, then organisations;
// without it the bar is as before.
// `friends`: how many asks to be friends wait (docs/design/people.md): the
// menu's Friends with that count, and a dot on the initial; without it (a
// guest, no account) the menu has no Friends.
// `wrong()`: whether there are errors to look at again, for the menu.
// Fires: friends, home, search (detail: the text), chipoff, settings, appsettings (the app's own, when it has them), docs, errors, lock, space (detail: an id)
class Header extends Kit {
  build() {
    this.classList.remove("searching");
    const fire = (name, detail) => this.dispatchEvent(new CustomEvent(name, { detail }));
    const service = this.opt("service", "Commonty");
    const home = el("button", { type: "button", className: "home", ariaLabel: `${service}: go home`, onclick: () => fire("home") },
      el("span", { className: "mark", ariaHidden: "true" }), icon("back", 22), el("span", { className: "name", text: service, title: service }));
    home.querySelector(".i-back").classList.add("back");
    const left = el("span", { className: "left" }, home);
    const pill = this.switcher(fire);
    const words = this.opt("placeholder") || "Search";
    this.searchField = el("input", { type: "search", ariaLabel: words, placeholder: words, autocomplete: "off",
      value: this._query ?? "",
      onkeydown: (e) => {
        if (e.key === "Enter" && this.searchField.value.trim()) fire("search", this.searchField.value.trim());
        if (e.key === "Escape") this.classList.remove("searching");
        const f = this.searchField, chips = this._chips ?? [];
        if (e.key === "Backspace" && chips.length && f.selectionEnd === 0 && !e.isComposing) { e.preventDefault(); fire("chipoff", chips.length - 1); }
      } });
    const chips = (this.opt("chips") ?? []).map((c, i) => el("button", { type: "button", className: "chip", title: c.label, ariaLabel: `${c.label}: take off`, onclick: (e) => { e.preventDefault(); fire("chipoff", i); } },
      el("span", { text: c.label }), icon("x", 14)));
    const marked = this.opt("monty") ? { dataset: { monty: this.opt("monty") } } : {};
    // no <label>: a press in it would be one of the first chip
    const mid = el("span", { className: "mid" }, el("span", { className: "search", onclick: () => this.searchField.focus(), ...marked }, icon("search", 16), chips.length ? el("span", { className: "chips" }, ...chips) : null, this.searchField));
    const searchOpen = el("button", { type: "button", className: "search-open", ariaLabel: "Search", ...marked,
      onclick: () => {
        if (this.classList.contains("no-search")) { fire("search", ""); return; }
        this.classList.add("searching");
        this.searchField.focus();
      } }, icon("search", 22));
    const item = (label, name) => el("button", { type: "button", role: "menuitem", text: label, onclick: () => { this.close(); fire(name); } });
    // an app's own settings first, under its name, then Friends and Commonty's Settings
    const own = this.opt("appSettings", "");
    const asks = this._friends;
    const has = typeof asks === "number";
    const friends = has ? item("Friends", "friends") : null;
    if (asks) friends.append(el("span", { className: "count", text: String(asks), ariaLabel: `${asks} waiting` }));
    this.menu = el("div", { role: "menu", hidden: true }, own ? item(own, "appsettings") : null, friends, item("Settings", "settings"), item("Backups", "backups"), item("Docs", "docs"), this.errors = item("Recent errors", "errors"), item("Lock", "lock"));
    this.meButton = el("button", { type: "button", className: "me", ariaLabel: `${this.opt("name", "Account")}${asks ? `, ${asks} waiting in Friends` : ""}`, ariaHasPopup: "menu", ariaExpanded: "false",
      text: (this.opt("name", "") || "?").slice(0, 1).toUpperCase(),
      onclick: () => (this.menu.hidden ? this.open() : this.close()) });
    if (asks) this.meButton.append(el("span", { className: "dot", ariaHidden: "true" }));
    const me = this.opt("me", true) !== false && this.opt("me") !== "false";
    this.meButton.hidden = !me;
    this.append(left, mid, el("span", { className: "end" }, searchOpen, pill, me ? this.meButton : null, me ? this.menu : null));
    this.classList.toggle("no-search", this.opt("search", true) === false);
    mid.hidden = this.opt("search", true) === false;
    this.classList.toggle("sub", Boolean(this.opt("sub", false)));
    this.classList.toggle("stays", Boolean(this.opt("stays", false)));
    if (!this.listening) {
      this.listening = true;
      document.addEventListener("pointerdown", (e) => { if (!this.contains(e.target)) { this.close(); this.closeSpaces(); } });
      document.addEventListener("keydown", (e) => { if (e.key === "Escape") { this.close(); this.closeSpaces(); } });
    }
  }
  // the field shown, the caret after what is in it
  type() {
    if (this.classList.contains("no-search")) return;
    this.classList.add("searching");
    const n = this.searchField.value.length;
    this.searchField.focus();
    this.searchField.setSelectionRange(n, n);
  }
  // one step in, or not: the bar is not made again, so what is typed in it stands
  get sub() { return Boolean(this._sub); }
  set sub(v) {
    this._sub = v;
    this.classList.toggle("sub", Boolean(v));
    // on a phone the search field stands where the way back is
    if (v) this.classList.remove("searching");
  }
  // the space switcher: the current space as a pill, and a menu of every
  // one, grouped (a group with none in it has no heading)
  switcher(fire) {
    const sp = this._spaces;
    this.classList.toggle("spaced", Boolean(sp));
    this.spaceMenu = null;
    if (!sp) return null;
    const square = (s) => el("span", { className: `sq ${s.colour}`, text: s.title.slice(0, 1).toUpperCase(), ariaHidden: "true" });
    const at = sp.list.find((s) => s.id === sp.current) ?? sp.list[0];
    const row = (s) => el("button", {
      type: "button", role: "menuitemradio", ariaChecked: String(s === at),
      onclick: () => { this.closeSpaces(); if (s !== at) fire("space", s.id); },
    }, square(s), el("span", { className: "sname", text: s.title, title: s.title }), s === at ? icon("check", 16) : null);
    const group = (title, list) => (list.length ? [el("span", { className: "group", text: title }), ...list.map(row)] : []);
    const own = sp.list.filter((s) => !s.id);
    const families = sp.list.filter((s) => s.id && s.kind === "family");
    const orgs = sp.list.filter((s) => s.id && s.kind !== "family");
    this.spaceMenu = el("div", { role: "menu", className: "spaces", ariaLabel: "Spaces", hidden: true },
      ...own.map(row), ...group("Family", families), ...group("Organisations", orgs));
    this.spaceButton = el("button", { type: "button", className: "space", ariaHasPopup: "menu", ariaExpanded: "false", ariaLabel: `Space: ${at.title}`,
      onclick: () => (this.spaceMenu.hidden ? this.openSpaces() : this.closeSpaces()) },
    square(at), el("span", { className: "sname", text: at.title, title: at.title }), icon("down", 14));
    return el("span", { className: "pill" }, this.spaceButton, this.spaceMenu);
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
    this.errors.hidden = !this.wrong?.();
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
prop(Header, "service", "chips", "stays", "search", "name", "query", "placeholder", "monty", "me", "spaces", "friends", "appSettings");
customElements.define("c-header", Header);

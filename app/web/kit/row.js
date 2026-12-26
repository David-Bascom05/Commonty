import { Kit, el, icon, prop } from "./dom.js";

// One row of a list: an icon, a title and a badge, and up to two actions.
// A `danger` action asks in the row itself first (`confirm`, Keep, the
// action again); with `askPin` the device PIN is asked there too, in the
// field with id "again". `rename` makes the second action an in-place
// rename with Save and Cancel (true, or what its field is given: its
// ariaLabel, its maxLength). Handlers: onaction, onaction2, onrename(name)
let asking = null;

class Row extends Kit {
  static handlers = ["onaction", "onaction2", "onrename"];
  build() {
    this.mode ??= "normal";
    const title = this.opt("title", "");
    const body = el("span", { className: "body" });
    if (this.mode === "editing") {
      this.field = el("input", { className: "rename", ariaLabel: "Name", ...this._rename, value: this.draft ?? title,
        onkeydown: (e) => { if (e.key === "Enter") this.save(); if (e.key === "Escape") this.set("normal"); } });
      body.append(this.field);
    } else {
      const t = el("span", { className: "title" }, el("span", { className: "text", text: title, title }));
      if (this.opt("badge")) t.append(el("c-badge", { text: this.opt("badge"), tone: this.opt("badgeTone", "green") }));
      body.append(t);
      if (this.opt("meta")) body.append(el("span", { className: "meta", text: this.opt("meta") }));
    }
    const acts = el("span", { className: "acts" });
    const act = (label, cls, fn) => el("button", { type: "button", className: `act ${cls}`, text: label, disabled: this.busy, onclick: fn });
    const action = this.opt("action", "");
    if (this.mode === "editing") {
      acts.append(act("Cancel", "", () => this.set("normal")), act("Save", "save", () => this.save()));
    } else if (this.mode === "confirming") {
      acts.append(el("span", { className: "ask", text: this.opt("confirm") || `${action}?` }));
      if (this.opt("askPin")) acts.append(el("c-pin", { id: "again", label: "Device PIN" }));
      acts.append(act("Keep", "", () => this.set("normal")), act(action, "danger", () => this.run(this.onaction)));
    } else {
      if (this.opt("action2")) {
        acts.append(act(this.opt("action2"), "", () => {
          if (this.opt("rename")) { this.draft = title; this.set("editing"); this.field?.focus(); }
          else this.run(this.onaction2);
        }));
      }
      if (action) {
        acts.append(act(action, "", () => {
          if (this.opt("danger")) this.set("confirming");
          else this.run(this.onaction);
        }));
      }
    }
    if (this._end) acts.append(this._end);
    this.append(icon(this.opt("icon", "info")), body, acts);
  }
  set(mode) {
    if (mode === "confirming") {
      if (asking && asking !== this) asking.set("normal");
      asking = this;
    } else if (asking === this) asking = null;
    if (this.mode === "editing" && this.field) this.draft = this.field.value;
    this.mode = mode;
    this.rebuild();
  }
  async run(fn) {
    if (!fn || this.busy) return;
    this.busy = true;
    // Keep the confirmation's PIN until its handler takes it. Rebuilding
    // here replaces the input with an empty one before the action runs.
    for (const button of this.querySelectorAll("button")) button.disabled = true;
    try { await fn(); } finally {
      this.busy = false;
      if (this.isConnected) this.set("normal");
    }
  }
  async save() {
    const name = this.field.value.trim();
    if (!name || name === this.opt("title")) { this.set("normal"); return; }
    await this.run(async () => { await this.onrename?.(name); this._title = name; });
  }
}
prop(Row, "icon", "title", "badge", "badgeTone", "action", "action2", "danger", "confirm", "rename", "askPin", "end", "meta");
customElements.define("c-row", Row);

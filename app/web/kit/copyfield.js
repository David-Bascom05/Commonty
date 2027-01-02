import { Kit, el, prop } from "./dom.js";

// One value of a record, read and copied: its `label` over the `value`, a large Copy at its end, and for a
// `secret` a Show and Hide (the value is dots until shown). `open` adds a button of that word (the
// website's). Pressing Copy fires "copy" (detail: the value) and the page puts it on the clipboard, and
// clears it as it always has; Open fires "open". Anything put in the element is drawn under the value
class CopyField extends Kit {
  build() {
    const kept = [...this.childNodes].filter((n) => !n.classList?.contains?.("cf"));
    const secret = this.opt("secret") !== undefined && this.opt("secret") !== false && this.opt("secret") !== "false";
    const value = String(this.opt("value", ""));
    this.shown = this.shown ?? false;
    const shown = !secret || this.shown;
    const acts = el("div", { className: "acts" });
    if (secret) acts.append(el("c-button", { label: this.shown ? "Hide" : "Show", variant: "secondary", onclick: () => { this.shown = !this.shown; this.rebuild(); } }));
    if (this.opt("open")) acts.append(el("c-button", { label: this.opt("open"), variant: "secondary", onclick: () => this.dispatchEvent(new CustomEvent("open", { detail: value })) }));
    if (this.opt("copy", "Copy") !== "") acts.append(el("c-button", { label: this.opt("copy", "Copy"), onclick: () => this.dispatchEvent(new CustomEvent("copy", { detail: value })) }));
    this.replaceChildren(el("div", { className: "cf" }, el("div", { className: "cf-words" },
      el("span", { className: "cf-label", text: this.opt("label", "") }),
      el("span", { className: `val${this.opt("mono") !== undefined && this.opt("mono") !== false ? " mono" : ""}`, text: shown ? value : "•".repeat(Math.min(value.length, 16)) }),
      ...kept), acts));
  }
}
prop(CopyField, "label", "value", "secret", "open", "copy", "mono");
customElements.define("c-copyfield", CopyField);

import { Kit, el, icon, prop } from "./dom.js";

// The button that keeps something on this device, the same in every app
// (here.js sets it). state: "" (not kept), coming, waits, kept; pct: how far
// it is; bytes: its size in words; why: what it waits for. small: the icon
// alone, for a row. Handlers: onkeep; onstop, while it comes and once it is here
class Keep extends Kit {
  static handlers = ["onkeep", "onstop"];
  build() {
    const state = this.opt("state", ""), pct = Math.floor(this.opt("pct", 0)), small = this.opt("small", false), size = this.opt("bytes", "");
    const words = { "": this.opt("label", "Download"), coming: `${pct}%`, waits: this.opt("why", "Waiting"), kept: "Downloaded" }[state];
    const does = { "": words, coming: "Stop downloading", waits: "Stop downloading", kept: "Remove download" }[state];
    this.className = `${state || "none"}${small ? " small" : ""}`;
    const face = state === "coming" || state === "waits"
      ? el("span", { className: "ring", style: `--p:${pct}%`, role: "progressbar", ariaLabel: "Downloading", ariaValueNow: String(pct) }, icon("x", 12))
      : icon(state === "kept" ? "ok" : "download", 18);
    const title = state === "waits" ? `${words}. ${does}` : size && state === "" ? `${does}, ${size}` : does;
    this.append(el("button", { type: "button", ariaLabel: title, title, onclick: (e) => { e.stopPropagation(); (state ? this.onstop : this.onkeep)?.(); } },
      face, small ? null : el("span", { text: words }), !small && size && state !== "waits" ? el("span", { className: "size", text: size }) : null));
  }
  focus() { this.querySelector("button")?.focus(); }
}
prop(Keep, "state", "pct", "bytes", "why", "small", "label");
customElements.define("c-keep", Keep);

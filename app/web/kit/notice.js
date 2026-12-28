import { Kit, el, icon, prop } from "./dom.js";

// tone: wait (default), ok, warn; or `failure` (failure.js) for what went
// wrong, with its words and Copy details
class Notice extends Kit {
  build() {
    const wrong = this._failure;
    const tone = wrong ? "warn" : this.opt("tone", "wait");
    this.classList.remove("ok", "warn");
    if (tone !== "wait") this.classList.add(tone);
    this.role = tone === "warn" ? "alert" : "status";
    // (one taken away meanwhile, as by a lock, is not kept after it)
    this.append(icon({ wait: "clock", ok: "ok", warn: "warn" }[tone] ?? "clock"), this.said = el("span", { text: wrong ? wrong.text ?? String(wrong) : this.opt("text", "") }));
    // asked for only when something is wrong
    if (wrong) import("./failure.js").then((m) => { if (this._failure !== wrong || !this.isConnected || this.querySelector(".c-copy")) return; const f = m.keep(m.failure(wrong)); this.said.textContent = f.text; this.append(...m.beside(f)); });
  }
}
prop(Notice, "tone", "text", "failure");
// words set after a failure take its place
Object.defineProperty(Notice.prototype, "text", { get() { return this._failure ? String(this._failure) : this.opt("text"); }, set(v) { this._failure = null; this._text = v; this.rebuild(); } });
customElements.define("c-notice", Notice);

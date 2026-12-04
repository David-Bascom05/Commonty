import { Kit, el, icon, prop } from "./dom.js";

// tone: wait (default), ok, warn
class Notice extends Kit {
  build() {
    const tone = this.opt("tone", "wait");
    this.classList.remove("ok", "warn");
    if (tone !== "wait") this.classList.add(tone);
    this.role = tone === "warn" ? "alert" : "status";
    this.append(icon({ wait: "clock", ok: "ok", warn: "warn" }[tone] ?? "clock"), el("span", { text: this.opt("text", "") }));
  }
}
prop(Notice, "tone", "text");
customElements.define("c-notice", Notice);

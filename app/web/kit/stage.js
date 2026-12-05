import { Kit, el, icon, prop } from "./dom.js";

// one numbered stage of a longer task: n, title, text, and anything put in
// `body`; state: done, now (default), later
class Stage extends Kit {
  build() {
    const state = this.opt("state", "now");
    this.className = state;
    const mark = el("span", { className: "mark" });
    if (state === "done") mark.append(icon("check"));
    else mark.textContent = String(this.opt("n", ""));
    const text = this.opt("text");
    this.append(mark, el("div", { className: "what" },
      el("span", { className: "title", text: this.opt("title", "") }),
      text ? el("span", { className: "text", text }) : null,
      this.opt("body") ?? null));
  }
}
prop(Stage, "n", "title", "text", "state", "body");
customElements.define("c-stage", Stage);

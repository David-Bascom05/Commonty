import { Kit, el, icon, prop } from "./dom.js";

// a code to write down or copy: shown once, selectable whole
class CodeBox extends Kit {
  build() {
    const code = el("code", { text: this.opt("value", "") });
    const label = el("span", { text: "Copy" });
    const copy = el("button", { type: "button", onclick: async () => {
      try {
        await navigator.clipboard.writeText(code.textContent);
        label.textContent = "Copied";
      } catch {
        // no clipboard here: select it for the person to copy
        getSelection().selectAllChildren(code);
      }
    } }, icon("copy", 14), label);
    this.append(code, copy);
  }
}
prop(CodeBox, "value");
customElements.define("c-codebox", CodeBox);

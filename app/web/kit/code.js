import { Kit, el, icon, link, prop } from "./dom.js";

// A file's text with line numbers, as text only: never markup. `text`;
// `language` (a name, for which lines are comments); `raw`: the file's raw
// address, or none for a plain view in place; `lineHref`: a line's address, by
// its number, for the numbers to lead to; `line`: the one shown and marked. Comment lines are green and
// lines that open with a keyword blue, as the design has it
const HASH = new Set(["Nix", "Shell", "Python", "YAML", "TOML", "Ruby", "Perl", "Makefile", "Dockerfile", "R"]);
const DASH = new Set(["Lean", "Haskell", "SQL", "Lua"]);
const KEYWORD = /^(use|fn|let|pub|impl|struct|enum|trait|type|match|if|else|for|while|loop|return|mod|const|static|import|export|from|function|class|def|async|await|package|func|var|interface|module|theorem|lemma|def|inherit|with|rec)\b/;

class Code extends Kit {
  build() {
    const text = this.opt("text", "");
    const lines = text.split("\n");
    if (lines.length > 1 && lines[lines.length - 1] === "") lines.pop();
    const lang = this.opt("language", ""), href = this.opt("lineHref"), at = this.opt("line");
    const comment = HASH.has(lang) ? /^(#|\/\/)/ : DASH.has(lang) ? /^(--|\/\/)/ : /^(\/\/|\/\*|\*|#!)/;
    const raw = this.opt("raw");
    const copyLabel = el("span", { className: "sr", text: "Copy file" });
    const copy = el("button", { type: "button", className: "square", ariaLabel: "Copy file", title: "Copy file", onclick: async () => {
      try { await navigator.clipboard.writeText(text); copy.classList.add("done"); } catch { getSelection().selectAllChildren(body); }
    } }, icon("copy", 16), copyLabel);
    const plainToggle = raw ? el("a", { className: "btn", href: raw, rel: "noreferrer", text: "Raw" })
      : el("button", { type: "button", className: "btn", text: this.plain ? "Lines" : "Raw", onclick: () => { this.plain = !this.plain; this.rebuild(); } });
    const n = lines.length;
    const head = el("div", { className: "code-head" }, el("span", { className: "count", text: `${n} ${n === 1 ? "line" : "lines"}` }), plainToggle, copy);
    let body;
    if (this.plain) {
      body = el("pre", { className: "plain", text });
    } else {
      body = el("div", { className: "lines" }, lines.map((t, i) => {
        const s = t.trimStart();
        const cls = comment.test(s) ? "t c" : KEYWORD.test(s) ? "t k" : "t";
        const n = { className: "n", text: String(i + 1) };
        return el("div", { className: i + 1 === at ? "line on" : "line" }, href ? link(href(i + 1), n) : el("span", n), el("span", { className: cls, text: t || " " }));
      }));
    }
    this.append(head, body);
    if (!this.plain && at) requestAnimationFrame(() => body.querySelector(".line.on")?.scrollIntoView({ block: "center" }));
  }
}
prop(Code, "text", "language", "raw", "lineHref", "line");
customElements.define("c-code", Code);

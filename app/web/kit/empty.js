import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// Nothing here: `icon`, `title`, a `line` more, and what to do about it
// (`action`, an element). `quiet`: the words alone, inside a list.
// `failure` (failure.js): a page or a popup that could not be shown, with
// what went wrong and Copy details; `action` then is trying again
adopt("empty", `
c-empty { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: var(--s3); min-height: 240px; padding: var(--s6); border: 2px dashed var(--edge); border-radius: var(--r-xl); color: var(--ink-3); text-align: center; }
c-empty.quiet { min-height: 0; padding: var(--s7) var(--s5); border: 0; }
c-empty .icon { width: 40px; height: 40px; }
c-empty b { font-size: var(--t-md); color: var(--ink); }
c-empty.quiet b { font-size: var(--t); font-weight: 400; color: var(--ink-3); }
c-empty p { margin: 0; max-width: 420px; overflow-wrap: anywhere; }
c-empty.wrong { border-style: solid; border-color: var(--line); }
c-empty.wrong > .icon { color: var(--danger-ink); }
c-empty .said { display: flex; align-items: center; gap: var(--s1); }
c-empty .c-copy { flex: none; margin: -6px 0; }
`);

class Empty extends Kit {
  build() {
    const quiet = Boolean(this.opt("quiet", false)), wrong = this._failure;
    this.classList.toggle("wrong", Boolean(wrong));
    this.role = wrong ? "alert" : null;
    this.classList.toggle("quiet", quiet);
    this.append(...[(wrong || this.opt("icon")) && !quiet ? icon(wrong ? "warn" : this.opt("icon")) : null, el("b", { text: this.opt("title", wrong ? "This could not be shown" : "Nothing here") }),
      wrong ? this.said = el("p", { className: "said" }, wrong.text ?? String(wrong)) : this.opt("line") ? el("p", { text: this.opt("line") }) : null, this._action].filter(Boolean));
    // (one taken away meanwhile, as by a lock, is not kept after it)
    if (wrong) import("./failure.js").then((m) => { if (this._failure !== wrong || !this.isConnected) return; const f = m.keep(m.failure(wrong)); this.said.replaceChildren(f.text, ...(this._action ? [m.copyDetails(f)] : m.beside(f))); });
  }
}
prop(Empty, "icon", "title", "line", "action", "quiet", "failure");
customElements.define("c-empty", Empty);

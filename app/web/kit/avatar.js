import { Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";

// A person or an organisation: `name`'s first letter on `colour` (green,
// navy, amber, teal, plum), or their picture `src`; `size` 24, 32 (usual), 40
// or 64; `square` for an organisation. The name beside it is what is read
adopt("avatar", `
c-avatar { --px: 32px; display: inline-flex; flex: none; align-items: center; justify-content: center; width: var(--px); height: var(--px); border-radius: 50%; overflow: hidden; background: var(--green); color: #fff;
  font: 700 var(--t-sm)/1 var(--sans); user-select: none; }
c-avatar.s24 { --px: 24px; font-size: var(--t-xs); } c-avatar.s40 { --px: 40px; font-size: var(--t-md); } c-avatar.s64 { --px: 64px; font-size: var(--t-xl); }
c-avatar.square { border-radius: 28%; }
c-avatar.navy { background: var(--navy-2); } c-avatar.amber { background: var(--amber); color: #16304F; } c-avatar.teal { background: #1F6F73; } c-avatar.plum { background: #5B3A6B; }
c-avatar img { width: 100%; height: 100%; object-fit: cover; }
@media (forced-colors: active) { c-avatar { border: 1px solid CanvasText; } }
`);

class Avatar extends Kit {
  build() {
    this.className = [`s${this.opt("size", 32)}`, this.opt("colour", "green"), this.opt("square", false) ? "square" : ""].filter(Boolean).join(" ");
    this.ariaHidden = "true";
    const letter = ([...this.opt("name", "")][0] ?? "?").toUpperCase();
    const src = this.opt("src");
    if (src) this.append(el("img", { alt: "", decoding: "async", src, onerror: () => this.replaceChildren(letter) }));
    else this.append(letter);
  }
}
prop(Avatar, "name", "src", "size", "colour", "square");
customElements.define("c-avatar", Avatar);

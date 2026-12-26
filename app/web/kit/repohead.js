import { Kit, el, icon, link, prop } from "./dom.js";

// The top of a repository's pages: owner/name, Public or Private, what it is
// about, and its tabs. `links`: { owner, repo } hrefs; `tabs`: [{ key,
// label, href, count }] (a count of 0 or none is not shown); `active`: a tab's key. Its links fire "go" (dom.js link).
// Tabs there is no room for are in a menu at the end, never past the edge
class RepoHead extends Kit {
  build() {
    const links = this._links ?? {};
    const pub = this.opt("public", true) !== false && this.opt("public") !== "false";
    const about = this.opt("about", "");
    this.append(...[
      el("div", { className: "name" }, icon("repo", 20),
        link(links.owner ?? "#", { className: "owner", text: this.opt("owner", "") }),
        el("span", { className: "slash", text: "/" }),
        link(links.repo ?? "#", { className: "repo", text: this.opt("repo", "") }),
        el("c-badge", { text: pub ? "Public" : "Private", tone: pub ? "green" : "amber" })),
      about ? el("p", { className: "about", text: about }) : null,
      this.row(),
    ].filter(Boolean));
  }
  row() {
    const tabs = (this._tabs ?? []).map((t) => link(t.href, { role: "tab", ariaSelected: String(t.key === this.opt("active")) },
      el("span", { text: t.label }), t.count ? el("span", { className: "count", text: t.count.toLocaleString("en-US") }) : null));
    const nav = el("nav", { className: "tabs", role: "tablist", ariaLabel: "Repository" }, tabs);
    let shown = null;
    const more = el("button", { type: "button", className: "more", ariaHasPopup: "menu", ariaExpanded: "false", onclick: async () => {
      if (shown) { shown.close(); return; }
      // read when it is first pressed, not before login
      const { menu } = await import("./menu.js");
      const under = tabs.filter((t) => t.hidden).map((t) => ({ label: t.firstChild.textContent, hint: t.children[1]?.textContent, onpick: () => t.click() }));
      if (shown || !more.isConnected || !under.length) return;
      shown = menu(more, under, { label: "More of the repository", align: "end", onclose: () => { shown = null; more.ariaExpanded = "false"; } });
      more.ariaExpanded = "true";
    } }, el("span", { text: "More" }), icon("down", 14));
    const fit = () => {
      if (!nav.isConnected) return;
      for (const t of tabs) t.hidden = false;
      more.remove();
      const over = () => nav.scrollWidth > nav.clientWidth + 1;
      if (!over()) return;
      nav.append(more);
      // the last ones first; the one that is open stays
      for (const t of [...tabs].reverse()) {
        if (!over()) break;
        if (t.ariaSelected !== "true") t.hidden = true;
      }
    };
    this.watch?.disconnect();
    this.watch = new ResizeObserver(fit);
    this.watch.observe(nav);
    // its words are wider or narrower once their font is there
    document.fonts?.ready.then(fit);
    return nav;
  }
}
prop(RepoHead, "owner", "repo", "public", "about", "links", "tabs", "active");
customElements.define("c-repohead", RepoHead);

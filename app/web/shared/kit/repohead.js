import { Kit, el, icon, link, prop } from "./dom.js";

// The top of a repository's pages: owner/name, Public or Private, what it is
// about, and its tabs. `links`: { owner, repo } hrefs; `tabs`: [{ key,
// label, href }]; `active`: a tab's key. Its links fire "go" (dom.js link)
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
      el("nav", { className: "tabs", role: "tablist", ariaLabel: "Repository" },
        (this._tabs ?? []).map((t) => link(t.href, { role: "tab", text: t.label, ariaSelected: String(t.key === this.opt("active")) }))),
    ].filter(Boolean));
  }
}
prop(RepoHead, "owner", "repo", "public", "about", "links", "tabs", "active");
customElements.define("c-repohead", RepoHead);

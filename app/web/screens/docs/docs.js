// Docs: the guides inside the app (docs/guide, built into it): their sidebar
// and search on the left, a page on the right
import { el } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import { go } from "../../app.js";
import { resolve, search, sections, slug, unpack } from "./guide.js";

let guides = null;
// the pages gone through since Docs was opened, and the screen before it
let trail = [];
let from = null;
let draw = null;

function unpacked([order, bundle]) {
  if (!guides) {
    document.head.append(el("link", { rel: "stylesheet", href: "screens/docs/docs.css" }));
    guides = { order: sections(JSON.parse(order)), pages: unpack(bundle) };
  }
  return guides;
}

// a Copy button for an address the app does not open, `shown` on the page
function copy(url, shown) {
  const button = el("c-button", { label: "Copy", variant: "quiet", size: "tiny", onclick: async () => {
    try {
      await navigator.clipboard.writeText(url);
      button.label = "Copied";
    } catch {
      // no clipboard here: select it for the person to copy
      getSelection().selectAllChildren(shown);
    }
  } });
  return button;
}

// the list and its search box, where the person asked to search
export function find() {
  const box = document.querySelector(".docs-page");
  box?.classList.remove("reading");
  box?.querySelector("input[type=search]")?.focus();
}

// the page before this one, else where the person was
export function back() {
  if (!draw) return false;
  if (trail.length > 1) {
    trail.pop();
    draw(trail.at(-1));
  } else {
    draw = null;
    go(from?.name ?? "home", from?.params ?? {});
  }
  return true;
}

export function show(box, params, files) {
  const { order, pages } = unpacked(files);
  from = params.from ?? null;
  trail = [];
  const list = el("nav", { className: "doc-list", ariaLabel: "Guides" });
  const article = el("article", { className: "doc-page" });
  const query = el("c-field", { id: "docs-search", type: "search", label: "Search the guides" });

  const open = (id, hash = "") => {
    if (trail.at(-1)?.id !== id || trail.at(-1)?.hash !== hash) trail.push({ id, hash });
    draw(trail.at(-1));
  };
  const read = (id) => { box.classList.add("reading"); open(id); };
  const side = () => {
    if (query.value.trim()) {
      const found = search(pages, query.value);
      list.replaceChildren(...(found.length ? [el("div", { className: "card rows" }, ...found.map((f) =>
        el("c-row", { icon: "file", title: f.title, meta: f.snippet, action: "Open", onaction: () => read(f.id) })))]
        : [el("p", { className: "empty", text: "Nothing found" })]));
    } else {
      list.replaceChildren(...order.flatMap((s) => {
        const title = s.titles.join(" · ");
        const nav = el("c-sidenav", { tabs: s.pages.map((id) => ({ key: id, label: pages.get(id).title })), active: trail.at(-1)?.id, label: title });
        nav.addEventListener("change", (e) => read(e.detail));
        return [el("h2", { text: title }), nav];
      }));
    }
  };

  const content = (id) => {
    const page = pages.get(id);
    const dir = id.split("/").slice(0, -1).join("/");
    const link = (url) => {
      const to = resolve(id, url);
      if (to && pages.has(to.id)) {
        return { make: (words) => el("button", { type: "button", className: "doc-link", onclick: () => open(to.id, to.hash) }, ...words) }; // a link inside a sentence, not a button
      }
      // the app opens nothing outside itself: the address is shown
      const address = url.replace(/^https:\/\/|\/$/g, "");
      return { make: (words) => {
        const said = words.map((w) => w.textContent).join("") === url;
        const shown = el("span", {}, ...(said ? words : [address]));
        return el("span", { className: "doc-out" }, ...(said ? [shown] : [...words, " (", shown, ")"]), " ", copy(url, shown));
      } };
    };
    const image = (src, alt) => el("img", { src: `guide/${dir}/${src}`, alt, loading: "lazy" });
    // the download's file names, which the site fills from the release
    const names = { appimage: "Commonty.AppImage", deb: "Commonty.deb", macArm: "the Apple silicon download" };
    const text = page.body.replace(/\{\{(\w+)_name\}\}/g, (_, k) => names[k] ?? k);
    const md = el("div", { className: "md" }, markdown(text, { link, image }));
    for (const h of md.querySelectorAll("h2, h3")) h.id = `doc-${slug(h.textContent)}`;
    return [el("h1", { text: page.title }), md];
  };

  draw = ({ id, hash }) => {
    article.replaceChildren(...content(id));
    article.parentElement.scrollTop = 0;
    if (hash) article.querySelector(`#doc-${slug(hash)}`)?.scrollIntoView();
    side();
  };

  query.addEventListener("input", side);
  const first = pages.has(params.page) ? params.page : order[0].pages[0];
  box.classList.toggle("reading", Boolean(params.page));
  box.replaceChildren(
    el("div", { className: "doc-side" },
      el("c-button", { variant: "quiet", icon: "back", label: "Back", onclick: () => back() }),
      query,
      list),
    el("div", { className: "doc-main" },
      el("c-button", { className: "doc-all", variant: "quiet", icon: "back", label: "All guides", onclick: () => box.classList.remove("reading") }),
      article));
  open(first);
}

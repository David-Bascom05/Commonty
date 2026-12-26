// Docs: the guides inside the app (docs/guide, built into it): their sidebar
// and search on the left, a page on the right
import { el, link as anchor } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import { go } from "../../app.js";
import { around, folders, resolve, slug, unpack } from "./guide.js";
import { find as search, passages } from "./find.js";
import "../../kit/search.js";
import "../../kit/tree.js";

let guides = null;
// the pages gone through since Docs was opened, and the screen before it
let trail = [];
let from = null;
let draw = null;

// the sidebar's open folders, kept on this device from one time to the next
const KEY = "docs-open";
class Open extends Set {
  constructor() {
    super();
    try { for (const p of JSON.parse(localStorage.getItem(KEY)) ?? []) super.add(p); } catch { /* none kept */ }
  }
  keep() { try { localStorage.setItem(KEY, JSON.stringify([...this])); } catch { /* this run only */ } }
  add(p) { super.add(p); this.keep(); return this; }
  delete(p) { const had = super.delete(p); this.keep(); return had; }
}
let opened = null;

// the download's file names, which the site fills from the release
const NAMES = { appimage: "Commonty.AppImage", deb: "Commonty.deb", macArm: "the Apple silicon download" };

function unpacked([order, bundle]) {
  if (!guides) {
    document.head.append(el("link", { rel: "stylesheet", href: "screens/docs/docs.css" }));
    const pages = unpack(bundle);
    const tree = folders(JSON.parse(order), pages);
    // where each is, as its result says it, and the names the site fills
    for (const p of pages.values()) {
      p.body = p.body.replace(/\{\{(\w+)_name\}\}/g, (_, k) => NAMES[k] ?? k);
      p.place = around(tree, p.id).at(-1).replaceAll("/", " > ");
      p.passages = passages(p.body);
    }
    guides = { tree, pages };
    opened = new Open();
  }
  return guides;
}

const firstOf = ([e]) => (e.kids ? firstOf(e.kids) : e.path);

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
  const { tree, pages } = unpacked(files);
  from = params.from ?? null;
  trail = [];
  const list = el("nav", { className: "doc-list", ariaLabel: "Guides" });
  const side = el("c-tree", { label: "Guides", items: tree, open: opened, pick: (e) => (e.kids ? side.toggle(e.path) : read(e.path)) });
  const heads = el("nav", { className: "doc-heads", ariaLabel: "On this page" });
  const article = el("article", { className: "doc-page" });
  const query = el("c-search", { id: "docs-search", label: "Search the guides" });

  const open = (id, hash = "") => {
    if (trail.at(-1)?.id !== id || trail.at(-1)?.hash !== hash) trail.push({ id, hash });
    draw(trail.at(-1));
  };
  const read = (id, hash) => { box.classList.add("reading"); open(id, hash); };
  // the guides found, the one the keyboard is at, and the search box saying so
  let found = [], at = -1;
  const pieces = (list) => list.map((p) => (p.hit ? el("mark", { text: p.text }) : p.text));
  const stand = (n) => {
    at = n;
    const rows = [...list.querySelectorAll(".doc-found")];
    rows.forEach((r, i) => { r.classList.toggle("at", i === at); r.ariaSelected = String(i === at); });
    query.input.ariaActiveDescendantElement = rows[at] ?? null;
    rows[at]?.scrollIntoView({ block: "nearest" });
  };
  const pick = (f) => read(f.page.id, slug(f.head));
  const listed = () => {
    if (query.value.trim()) {
      found = search(pages.values(), query.value);
      list.replaceChildren(found.length ? el("div", { className: "doc-results", role: "listbox", ariaLabel: "Guides found" }, ...found.map((f, i) =>
        anchor(`#${f.page.id}`, { className: "doc-found", role: "option", tabIndex: -1, dataset: { page: f.page.id }, ongo: () => { stand(i); pick(f); } },
          el("span", { className: "title" }, ...pieces(f.title)),
          el("span", { className: "place", text: f.page.place }),
          el("span", { className: "text", title: f.text.map((p) => p.text).join("") }, ...pieces(f.text)))))
        : el("p", { className: "empty", text: "Nothing found" }));
      list.scrollTop = 0;
      stand(-1);
      shown();
    } else if (side.parentElement !== list) {
      found = [];
      list.replaceChildren(side);
    }
  };
  // the shown guide among those found
  const shown = () => { for (const r of list.querySelectorAll(".doc-found")) r.classList.toggle("on", r.dataset.page === trail.at(-1)?.id); };
  query.addEventListener("keydown", (e) => {
    const to = { ArrowDown: at + 1, ArrowUp: at < 0 ? found.length - 1 : at - 1 }[e.key];
    if (!found.length || e.isComposing) return;
    if (to !== undefined) { e.preventDefault(); stand((to + found.length) % found.length); }
    else if (e.key === "Enter") { e.preventDefault(); stand(Math.max(at, 0)); pick(found[at]); }
  });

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
    const md = el("div", { className: "md" }, markdown(page.body, { link, image }));
    for (const h of md.querySelectorAll("h2, h3")) h.id = `doc-${slug(h.textContent)}`;
    return [el("h1", { text: page.title }), md];
  };

  // the headings beside the guide: the one being read is marked. Where that is
  // goes down the window as the guide does, so the last ones have their turn too
  let parts = [], gone = null;
  const mark = (h) => {
    [...heads.children].forEach((a, i) => {
      a.ariaCurrent = parts[i] === h ? "location" : null;
      if (parts[i] === h) heads.scrollTop = Math.min(a.offsetTop, Math.max(heads.scrollTop, a.offsetTop + a.offsetHeight - heads.clientHeight));
    });
  };
  const follow = () => {
    const main = article.parentElement;
    if (gone !== null && Math.abs(main.scrollTop - gone) < 2) return; // still where a press went
    gone = null;
    const most = main.scrollHeight - main.clientHeight, top = main.getBoundingClientRect().top;
    const line = top + 32 + (most > 0 ? main.scrollTop / most : 0) * (main.clientHeight - 32);
    mark(parts.findLast((h) => h.getBoundingClientRect().top <= line) ?? parts[0]);
  };
  const goTo = (h) => { h.scrollIntoView(); gone = article.parentElement.scrollTop; mark(h); };

  draw = ({ id, hash }) => {
    article.replaceChildren(...content(id));
    article.parentElement.scrollTop = 0;
    parts = [...article.querySelectorAll(".md h2, .md h3")];
    heads.replaceChildren(...parts.map((h) => anchor(`#${h.id}`, { className: h.localName, text: h.textContent, ongo: () => goTo(h) })));
    const asked = hash && article.querySelector(`#doc-${slug(hash)}`);
    gone = null;
    if (asked) goTo(asked); else follow();
    for (const p of around(tree, id)) if (!opened.has(p)) opened.add(p);
    side.current = id;
    if (!list.firstChild) listed();
    shown();
    side.querySelector(".leaf.on")?.scrollIntoView({ block: "nearest" });
  };

  query.addEventListener("input", listed);
  const first = pages.has(params.page) ? params.page : firstOf(tree);
  box.classList.toggle("reading", Boolean(params.page));
  box.replaceChildren(
    el("div", { className: "doc-side" },
      el("c-button", { variant: "quiet", icon: "back", label: "Back", onclick: () => back() }),
      query,
      list),
    el("div", { className: "doc-main", onscroll: follow },
      el("c-button", { className: "doc-all", variant: "quiet", icon: "back", label: "All guides", onclick: () => box.classList.remove("reading") }),
      article, heads));
  open(first);
}

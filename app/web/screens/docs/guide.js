// The guides (docs/guide), as the app and commonty.org both read them: front
// matter, the sidebar's order, links between pages and the search. No page
// elements here, so the site's build and the tests use it too

export function frontMatter(source) {
  const m = /^---\n([\s\S]*?)\n---\n/.exec(source);
  const meta = {};
  for (const line of m ? m[1].split("\n") : []) {
    const at = line.indexOf(":");
    if (at > 0) meta[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return { meta, body: m ? source.slice(m[0].length) : source };
}

// pages.txt as the app's build writes it: each page's id and text, a NUL
// after each
export function unpack(bundle) {
  const parts = bundle.split("\0");
  const pages = new Map();
  for (let i = 0; i + 1 < parts.length; i += 2) {
    const { meta, body } = frontMatter(parts[i + 1]);
    pages.set(parts[i], { id: parts[i], title: meta.title ?? parts[i], description: meta.description ?? "", body });
  }
  return pages;
}

// order.json's groups flat, each with its pages and the titles above it
export function sections(order, above = []) {
  return order.flatMap((g) => {
    const titles = [...above, g.title];
    return [...(g.pages?.length ? [{ titles, pages: g.pages }] : []), ...sections(g.groups ?? [], titles)];
  });
}

// order.json's groups as folders in folders, for the sidebar's tree: a
// folder's path is the titles down to it, a page's its id
export function folders(order, pages, above = "") {
  return order.map((g) => {
    const path = `${above}${g.title}`;
    return { path, name: g.title, dir: true, kids: [...folders(g.groups ?? [], pages, `${path}/`), ...(g.pages ?? []).map((id) => ({ path: id, name: pages.get(id).title }))] };
  });
}

// the folders entry `path` is in, the outermost first; null where it is not
export function around(entries, path) {
  for (const e of entries) {
    if (e.path === path) return [];
    const inner = e.kids && around(e.kids, path);
    if (inner) return [e.path, ...inner];
  }
  return null;
}

// where a link on page `from` leads: a page and its heading, or null for an
// address outside the guides
export function resolve(from, link) {
  if (/^[a-z][a-z0-9+.-]*:|^\//i.test(link)) return null;
  const [path, hash = ""] = link.split("#");
  if (!path) return { id: from, hash };
  if (!path.endsWith(".md")) return null;
  const out = from.split("/").slice(0, -1);
  for (const part of path.slice(0, -3).split("/")) {
    if (part === "..") out.pop();
    else if (part !== ".") out.push(part);
  }
  return { id: out.join("/"), hash };
}

export const slug = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

// the words of a page without its Markdown, on one line
export const plain = (body) => body.replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/^[#>]+ |^```.*$|\*\*|`/gm, "").replace(/\s+/g, " ").trim();

// pages holding every word asked for: in the title first, then the
// headings, then the text, each with the words around the first one
export function search(pages, query) {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const has = (text) => words.every((w) => text.toLowerCase().includes(w));
  const found = [];
  for (const p of pages.values()) {
    const text = plain(p.body);
    if (!has(`${p.title} ${p.description} ${text}`)) continue;
    const heads = p.body.split("\n").filter((l) => /^#{2,3} /.test(l)).join(" ");
    const at = Math.max(0, text.toLowerCase().indexOf(words[0]) - 30);
    found.push({ id: p.id, title: p.title, snippet: `${at ? "…" : ""}${text.slice(at, at + 90)}`, rank: has(p.title) ? 0 : has(heads) ? 1 : 2 });
  }
  return found.sort((a, b) => a.rank - b.rank || a.title.localeCompare(b.title));
}

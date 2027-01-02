// The guides (docs/guide), as the app and commonty.org both read them: front
// matter, the sidebar's order, and links between pages (the search: find.js). No page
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
    pages.set(parts[i], { id: parts[i], title: meta.title ?? parts[i], description: meta.description ?? "", needs: meta.needs ?? "", body });
  }
  return pages;
}

// the guides and their order without those of what does not work here yet
// (`needs` in a page's front matter), nor any paragraph or list entry with a
// link to one: a page keeps such words to paragraphs and entries of their own
export function without(needs, order, pages) {
  const gone = (id) => pages.get(id)?.needs === needs;
  const leads = (id, text) => [...text.matchAll(/\]\(([^)\s]+)\)/g)].some((m) => gone(resolve(id, m[1])?.id));
  const body = (p) => p.body.split("\n\n").flatMap((part) => {
    if (!leads(p.id, part)) return [part];
    const entries = part.split("\n");
    return entries.every((l) => /^\s*(- |\d+\. )|^$/.test(l)) ? [entries.filter((l) => !leads(p.id, l)).join("\n")] : [];
  }).join("\n\n");
  const less = (groups) => groups.map((g) => ({ ...g, ...(g.pages && { pages: g.pages.filter((id) => !gone(id)) }), ...(g.groups && { groups: less(g.groups) }) }));
  return { order: less(order), pages: new Map([...pages].filter(([id]) => !gone(id)).map(([id, p]) => [id, { ...p, body: body(p) }])) };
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

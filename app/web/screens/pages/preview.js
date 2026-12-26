// A web link as a card (docs/design/pages.md, Web links): what the page it leads to
// says of itself. The site is asked only when the person says "Show preview"
"use strict";

const web = (r) => /^https?:\/\//i.test(r.link ?? "");
// where the line leads first
export const linkIn = (b) => (b.table ? null : (b.spans ?? []).find(web)?.link ?? null);
// the line is that link and nothing else, or empty: it becomes the card itself
export const alone = (b) => b.type === "text" && (!b.text?.trim() || ((b.spans ?? []).some(web) && b.spans.every((r) => (web(r) && r.link === linkIn(b)) || !r.text.trim())));
export const siteOf = (url) => { try { return new URL(url).hostname.replace(/^www\./, ""); } catch { return url; } };

// the edits that make a card of `r` ({ title, about, name? }): of the line `b`, or behind it
export function cardEdits(b, url, r, { own = alone(b), id = () => `new-${crypto.randomUUID()}`, column = null } = {}) {
  const block = own ? b.id : id(), out = [];
  if (!own) {
    out.push({ do: "add_block", after: b.id, new: block, type: "text" });
    if (b.depth) out.push({ do: "set_prop", block, key: "depth", value: b.depth });
    if (column) out.push({ do: "set_prop", block, key: "column", value: column });
  }
  out.push({ do: "set_text", block, text: r.title }, { do: "mark", block, start: 0, end: r.title.length, key: "link", on: true, value: url }, { do: "set_prop", block, key: "preview", value: r.about ?? "" });
  if (r.name) out.push({ do: "set_prop", block, key: "name", value: r.name });
  return out;
}

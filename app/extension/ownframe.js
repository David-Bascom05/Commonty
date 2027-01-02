// Whether a frame is the page's own (docs/design/extension.md, Safety): of the
// same address, or by https of a name under the page's, as a shop's page has
// its sign-in at login.shop.example. Never the other way round, nor beside it:
// whoever is given a name under a site is not that site. Both are origins as
// the browser says them
{
  const url = (o) => { try { return new URL(o); } catch { return null; } };
  // by the names alone: what the page's side can say
  const under = (frame, page) => {
    if (!frame || !page || frame === "null") return false;
    if (frame === page) return true;
    const f = url(frame), p = url(page), over = p?.hostname.replace(/^www\./, "");
    return Boolean(f && p) && f.protocol === "https:" && p.protocol === "https:" && f.port === p.port && over.includes(".") && (f.hostname === over || f.hostname.endsWith(`.${over}`));
  };
  let rules; // read once, where first needed
  /** The site a name belongs to, itself or one above it; null for one like github.io, under which others get theirs */
  const site = (host) => {
    rules ??= new Set(globalThis.suffixes.split(" "));
    const l = host.split(".");
    for (let i = 0; i < l.length; i++) {
      const name = l.slice(i).join(".");
      if (rules.has(`!${name}`)) return name;
      if (rules.has(name) || (i + 1 < l.length && rules.has(`*.${l.slice(i + 1).join(".")}`)) || i + 1 === l.length) return i ? l.slice(i - 1).join(".") : null;
    }
    return null;
  };
  /** The whole rule, in the worker, which has the list: `around` is every page around the frame */
  const ownFrame = (frame, ...around) => around.length > 0 && around.every((page) => {
    if (!under(frame, page) || frame === page) return under(frame, page);
    const of = site(url(frame).hostname);
    return of !== null && of === site(url(page).hostname);
  });
  globalThis.commonty = { ...globalThis.commonty, under, ownFrame, siteOf: site };
}

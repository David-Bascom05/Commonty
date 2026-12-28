// Whether a frame is the page's own (docs/design/extension.md, Safety): of the
// same address, or by https of a name under the page's, as a shop's page has
// its sign-in at login.shop.example. Never the other way round, nor beside it:
// whoever is given a name under a site is not that site. Both are origins as
// the browser says them
globalThis.commonty = {
  ...globalThis.commonty,
  ownFrame(frame, page) {
    if (!frame || !page || frame === "null") return false;
    if (frame === page) return true;
    try {
      const [f, p] = [new URL(frame), new URL(page)], over = p.hostname.replace(/^www\./, "");
      return f.protocol === "https:" && p.protocol === "https:" && f.port === p.port && over.includes(".") && (f.hostname === over || f.hostname.endsWith(`.${over}`));
    } catch { return false; }
  },
};

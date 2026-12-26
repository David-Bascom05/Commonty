// On every page: is there a field to type in? Nothing else is looked at, and
// nothing more is loaded, until there is one (docs/design/extension.md, Parts)
{
  const FIELD = "input:not([type=hidden],[type=submit],[type=button],[type=checkbox],[type=radio],[type=file])";
  let seen;
  // the element really meant, in shadow roots too, closed ones included: from
  // outside only its host is told of, and the focus is on it by then
  const rootIn = (e) => e.shadowRoot ?? (e instanceof HTMLElement ? e.openOrClosedShadowRoot ?? chrome.dom?.openOrClosedShadowRoot?.(e) : null) ?? null;
  const within = (t) => { for (let r; t instanceof Element && (r = rootIn(t))?.activeElement;) t = r.activeElement; return t; };
  let hand = -Infinity;
  globalThis.commonty = { ...globalThis.commonty, rootIn, within, pressed: null };
  const look = (root) => {
    if (seen !== undefined && !seen.takeRecords) return true;
    if (!root.querySelector?.(FIELD) && !root.matches?.(FIELD) && !root.shadowRoot?.querySelector(FIELD)) return false;
    seen?.disconnect();
    seen = true;
    chrome.runtime.sendMessage({ do: "field" }).catch(() => {});
    return true;
  };
  if (!look(document)) {
    seen = new MutationObserver((all) => {
      for (const m of all) for (const n of m.addedNodes) if (n.nodeType === 1 && look(n)) return;
    });
    seen.observe(document, { childList: true, subtree: true });
    // a field in a shadow root is not found by looking from outside: the
    // first press or Tab into one is, and page.js answers that very one
    const EVENTS = ["pointerdown", "keydown", "focusin", "click"];
    const reach = (e) => {
      if (!e.isTrusted) return;
      if (e.type === "pointerdown" || (e.type === "keydown" && e.key === "Tab")) hand = performance.now();
      const t = within(e.composedPath()[0]);
      if (seen !== true && t?.matches?.(FIELD)) {
        if (performance.now() - hand < 1000) globalThis.commonty.pressed = t;
        look(t);
      }
      if (seen === true) for (const t of EVENTS) removeEventListener(t, reach, true);
    };
    for (const t of EVENTS) addEventListener(t, reach, true);
  }
}

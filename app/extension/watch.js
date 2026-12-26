// On every page: is there a field to type in? Nothing else is looked at, and
// nothing more is loaded, until there is one (docs/design/extension.md, Parts)
{
  const FIELD = "input:not([type=hidden],[type=submit],[type=button],[type=checkbox],[type=radio],[type=file])";
  let seen;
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
    // first press or Tab into one is
    const reach = (e) => { if (seen !== true && e.isTrusted && e.composedPath()[0]?.matches?.(FIELD)) look(e.composedPath()[0]); if (seen === true) for (const t of ["focusin", "pointerdown"]) removeEventListener(t, reach, true); };
    for (const t of ["focusin", "pointerdown"]) addEventListener(t, reach, true);
  }
}

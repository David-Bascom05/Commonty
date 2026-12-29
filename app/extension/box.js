// A page of the extension's own on top of a site: in a closed shadow root in
// the browser's top layer, so that nothing of the site lies over it, and gone
// when the site moves it. Used for the menu and for the questions
if (!globalThis.commonty?.box) {
  const up = new Map(); // by token

  /** Puts `page` up where `css` says; `edge` is the side that stays put as
   *  it grows. `gone` is told when it ends. While the page has a window of
   *  its own open over itself (a modal dialog) nothing outside that can be
   *  pressed: then it goes in there, the one `by` is in, or the last one */
  const over = (by) => {
    for (let at = by; at; at = at.parentElement ?? at.getRootNode().host) if (at.matches("dialog:modal")) return at;
    return [...document.querySelectorAll("dialog:modal")].at(-1) ?? document.documentElement;
  };
  // ---- Firefox: whether a person sees what they press ----
  // Our host is in the browser's top layer, where only what came up after it lies
  // over it. So: nothing did (else ours goes up again, and has its moment to be
  // seen anew), the page has not faded, clipped or turned it, and what is under
  // five points of it is it. What is in a shadow root is not told of when it goes
  // up again: over ours, it counts as covering it. Only in the window's own page:
  // a frame cannot tell what lies over itself, and has its menu drawn there
  const TOP = ":popover-open, :modal, :fullscreen";
  const inside = (e) => e.shadowRoot ?? e.openOrClosedShadowRoot ?? null;
  const tops = (root = document, deep = false, all = []) => {
    for (const e of root.querySelectorAll(TOP)) all.push({ e, deep });
    for (const e of root.querySelectorAll("*")) { const r = inside(e); if (r && ![...up.values()].some((u) => u.host === e)) tops(r, true, all); }
    return all;
  };
  const overlap = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
  const PLAIN = { opacity: "1", filter: "none", transform: "none", clipPath: "none", maskImage: "none", mixBlendMode: "normal", visibility: "visible", rotate: "none", scale: "none", translate: "none", zoom: "1" };
  const covered = (host, before, full) => {
    // the browser tells of full screen a moment after it changed: looked at too
    if (window !== top || !host.matches(":popover-open") || document.fullscreenElement !== full) return true;
    const css = getComputedStyle(host), r = host.getBoundingClientRect();
    if (Object.entries(PLAIN).some(([k, v]) => (css[k] ?? v) !== v) || host.getAnimations().length || r.height < 20) return true;
    if ([[0.5, 0.5], [0.05, 0.1], [0.95, 0.1], [0.05, 0.9], [0.95, 0.9]].some(([x, y]) => document.elementFromPoint(r.x + r.width * x, r.y + r.height * y) !== host)) return true;
    return tops().some(({ e, deep }) => {
      if (e === host) return false;
      if (!before.has(e) || globalThis.commontyRaised?.has(e)) return true;
      return deep && [e, ...e.querySelectorAll("*")].some((x) => overlap(x.getBoundingClientRect(), r));
    });
  };

  const box = (page, token, css, edge, gone = () => {}, by = null) => {
    const host = document.createElement("div");
    const all = { all: "initial", position: "fixed", margin: "0", padding: "0", border: "0", background: "transparent", height: "0", inset: "auto", overflow: "visible", ...css };
    for (const [k, v] of Object.entries(all)) host.style.setProperty(k, v, "important");
    const frame = document.createElement("iframe");
    frame.title = "Commonty";
    frame.src = `${chrome.runtime.getURL(page)}#${token}`;
    frame.style.cssText = "display:block;border:0;width:100%;height:100%;color-scheme:light";
    host.popover = "manual";
    host.attachShadow({ mode: "closed" }).append(frame);
    over(by).append(host);
    // in Chromium the menu hears it from the browser (seen.js)
    const says = "isVisible" in IntersectionObserverEntry.prototype;
    let before, full, since = 0, looked = 0;
    const raise = () => {
      if (host.matches(":popover-open")) host.hidePopover();
      before = says ? null : new Set(tops().map(({ e }) => e));
      for (const e of before ?? []) globalThis.commontyRaised?.delete(e);
      host.showPopover();
      full = document.fullscreenElement;
      since = 0;
    };
    raise();
    const clear = () => {
      if (!covered(host, before, full)) { since ||= performance.now(); return performance.now() - since > 250; }
      raise();
      return false;
    };
    const close = () => {
      if (!up.delete(token)) return;
      host.remove();
      gone();
      chrome.runtime.sendMessage({ do: "closed", token }).catch(() => {});
    };
    up.set(token, { host, close, clear });
    // the page moved it, or took it away: gone, before it can lie under a
    // press meant for something else
    const put = host.getBoundingClientRect();
    const still = () => {
      if (!up.has(token)) return;
      const now = host.getBoundingClientRect();
      if (!host.isConnected || Math.abs(now.x - put.x) > 1 || Math.abs(now.width - put.width) > 1 || Math.abs(now[edge] - put[edge]) > 1) close();
      else {
        if (!says && performance.now() - looked > 100) { looked = performance.now(); clear(); }
        requestAnimationFrame(still);
      }
    };
    requestAnimationFrame(still);
    return { token, close };
  };

  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (from.id !== chrome.runtime.id || from.tab) return;
    if (m.do === "clear") return void (up.has(m.token) && answer(up.get(m.token).clear()));
    if (m.do === "size") up.get(m.token)?.host.style.setProperty("height", `${Math.min(m.height, 400)}px`, "important");
    else if (m.do === "close") up.get(m.token)?.close();
    // a question, at the top right of the window
    else if (m.do === "bar") {
      const width = Math.min(380, document.documentElement.clientWidth - 24);
      box(m.passkey === true ? "passkey.html" : "keep.html", m.token, { width: `${width}px`, top: "12px", left: `${document.documentElement.clientWidth - width - 12}px` }, "top");
    }
  });
  globalThis.commonty = { ...globalThis.commonty, box, ours: (e) => [...up.values()].some((u) => u.host === e) };
}

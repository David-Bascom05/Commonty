// In a frame that has a field: the menu brought up when a person chooses a
// login field, and the values put in after they press one. It never holds a
// secret before that press, and never reads what is typed
if (!globalThis.commonty.page) {
  const { find, read } = globalThis.commonty;
  let open = null; // the menu up now: { host, field, token }
  let tabbed = -Infinity;

  // only in a frame of the page's own site, all the way up: a frame of
  // another site is not offered anything yet
  const own = (() => { try { return [...(location.ancestorOrigins ?? [])].every((o) => o === location.origin) && location.origin !== "null"; } catch { return false; } })();

  /** The login form a field is in, as found now: { username, password } elements */
  const form = (field) => {
    const { fields, at } = read(document);
    for (const g of find(fields)) {
      if (g.kind !== "login" && g.kind !== "name") continue;
      const of = (role) => (g.fields[role] ?? []).map(at)[0];
      const f = { username: of("username"), password: of("password") };
      if (!field || f.username === field || f.password === field) return f;
    }
    return null;
  };

  const close = () => {
    if (!open) return;
    const { host, token } = open;
    open = null;
    host.remove();
    chrome.runtime.sendMessage({ do: "closed", token }).catch(() => {});
  };

  // the menu: the extension's own page, in a closed shadow root in the
  // browser's top layer, so that nothing of the site lies over it
  const show = (field, token) => {
    const r = field.getBoundingClientRect();
    const host = document.createElement("div");
    const width = Math.min(Math.max(r.width, 300), 400);
    const below = innerHeight - r.bottom > 220 || r.top < 220;
    const left = Math.max(8, Math.min(r.left, innerWidth - width - 8));
    const css = { all: "initial", position: "fixed", margin: "0", padding: "0", border: "0", background: "transparent", width: `${width}px`, height: "0", inset: "auto", left: `${left}px`, overflow: "visible", ...(below ? { top: `${r.bottom + 6}px` } : { bottom: `${innerHeight - r.top + 6}px` }) };
    for (const [k, v] of Object.entries(css)) host.style.setProperty(k, v, "important");
    const frame = document.createElement("iframe");
    frame.title = "Commonty";
    frame.src = `${chrome.runtime.getURL("menu.html")}#${token}`;
    frame.style.cssText = "display:block;border:0;width:100%;height:100%;color-scheme:light";
    host.popover = "manual";
    host.attachShadow({ mode: "closed" }).append(frame);
    document.documentElement.append(host);
    host.showPopover();
    open = { host, field, token };
    // the page moved it, or took it away: gone, before it can lie under a
    // press meant for something else
    const put = host.getBoundingClientRect();
    const still = () => {
      if (open?.host !== host) return;
      const now = host.getBoundingClientRect();
      if (!host.isConnected || Math.abs(now.x - put.x) > 1 || Math.abs(now.width - put.width) > 1 || (below ? Math.abs(now.y - put.y) > 1 : Math.abs(now.bottom - put.bottom) > 1)) close();
      else requestAnimationFrame(still);
    };
    requestAnimationFrame(still);
  };

  const offer = async (field) => {
    if (!own || open?.field === field || !form(field)) return;
    close();
    // not randomUUID: a page over http has none
    const token = [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
    const up = chrome.runtime.sendMessage({ do: "menu", token }).catch(() => null);
    show(field, token); // of no height until its page has something to show
    if (await up !== true && open?.token === token) close();
  };
  const target = (e) => { const t = e.composedPath()[0]; return t?.localName === "input" ? t : null; };

  addEventListener("click", (e) => { if (e.isTrusted && target(e)) offer(target(e)); else if (e.isTrusted) close(); }, true);
  addEventListener("focusin", (e) => { if (e.isTrusted && target(e) && performance.now() - tabbed < 500) offer(target(e)); }, true);
  addEventListener("input", (e) => { if (e.isTrusted) close(); }, true);
  addEventListener("scroll", close, true);
  addEventListener("resize", close);
  addEventListener("keydown", (e) => {
    if (!e.isTrusted) return;
    if (e.key === "Tab") { tabbed = performance.now(); close(); return; }
    if (!open || !["ArrowDown", "ArrowUp", "Enter", "Escape"].includes(e.key)) return;
    if (e.key === "Enter" && !open.moved) return close(); // the site's own Enter
    if (e.key.startsWith("Arrow")) open.moved = true;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.key === "Escape") return close();
    chrome.runtime.sendMessage({ do: "key", token: open.token, key: e.key }).catch(() => {});
  }, true);

  const put = (e, v) => {
    if (!e || e.readOnly || e.disabled || typeof v !== "string") return;
    e.focus();
    e.value = v;
    for (const t of ["input", "change"]) e.dispatchEvent(new Event(t, { bubbles: true, composed: true }));
  };

  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (from.id !== chrome.runtime.id || from.tab) return;
    if (m.do === "size" && open?.token === m.token) open.host.style.setProperty("height", `${Math.min(m.height, 400)}px`, "important");
    else if (m.do === "close" && open?.token === m.token) close();
    else if (m.do === "fill") {
      // the fields as they are found now: a page may have changed since
      const f = m.token ? (open?.token === m.token ? form(open.field) : null) : form(null);
      close();
      if (f && own) { put(f.username, m.values.username); put(f.password, m.values.password); }
      answer(Boolean(f && own));
    }
  });
  globalThis.commonty.page = true;
}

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
    host.showPopover();
    const close = () => {
      if (!up.delete(token)) return;
      host.remove();
      gone();
      chrome.runtime.sendMessage({ do: "closed", token }).catch(() => {});
    };
    up.set(token, { host, close });
    // the page moved it, or took it away: gone, before it can lie under a
    // press meant for something else
    const put = host.getBoundingClientRect();
    const still = () => {
      if (!up.has(token)) return;
      const now = host.getBoundingClientRect();
      if (!host.isConnected || Math.abs(now.x - put.x) > 1 || Math.abs(now.width - put.width) > 1 || Math.abs(now[edge] - put[edge]) > 1) close();
      else requestAnimationFrame(still);
    };
    requestAnimationFrame(still);
    return { token, close };
  };

  chrome.runtime.onMessage.addListener((m, from) => {
    if (from.id !== chrome.runtime.id || from.tab) return;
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

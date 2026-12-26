// The one part that speaks to the app (docs/design/extension.md, Where the
// keys are): it carries questions and answers and keeps no item and no
// secret. The site is always the browser's own record of who is asking
const HOST = "org.commonty.passwords";
let port = null, n = 0, idle = 0;
const waiting = new Map();

function ask(what, person = false) {
  return new Promise((done) => {
    if (!port) {
      port = chrome.runtime.connectNative(HOST);
      port.onMessage.addListener((m) => { waiting.get(m.n)?.(m); waiting.delete(m.n); });
      port.onDisconnect.addListener(() => {
        void chrome.runtime.lastError;
        port = null;
        for (const f of waiting.values()) f({ why: "away" });
        waiting.clear();
      });
    }
    const id = ++n;
    waiting.set(id, done);
    clearTimeout(idle);
    idle = setTimeout(() => { if (!waiting.size) { port?.disconnect(); port = null; } }, 25_000);
    port.postMessage({ n: id, person, ask: what });
  });
}

const origin = (url) => { try { const o = new URL(url).origin; return /^https?:/.test(o) ? o : null; } catch { return null; } };
// the menus up now, by the token their frame made: where each belongs
const menus = new Map();

// a page's frame, or the menu's own
chrome.runtime.onMessage.addListener((m, from, answer) => {
  if (from.id !== chrome.runtime.id || !from.tab) return;
  const at = { tabId: from.tab.id, documentIds: [from.documentId] };
  if (m.do === "field") {
    chrome.scripting.executeScript({ target: at, files: ["find.js", "read.js", "page.js"] }).catch(() => {});
  } else if (m.do === "menu") {
    const site = from.origin;
    if (!origin(site) || site !== origin(from.tab.url)) { answer(false); return; }
    // asked while the menu's page loads, which draws nothing until there is
    // something to show
    const first = ask({ do: "passwords.fits", origin: site });
    menus.set(m.token, { tab: from.tab.id, document: from.documentId, site, first });
    first.then((v) => {
      const up = v.ok ? v.ok.logins.length > 0 : v.why === "locked" || v.why === "closed";
      if (!up) menus.delete(m.token);
      answer(up);
    });
    return true;
  } else if (m.do === "closed") menus.delete(m.token);
  else if (m.do === "key") menus.get(m.token)?.port?.postMessage({ key: m.key });
});

// the extension's own pages: the menu, and the popup
chrome.runtime.onConnect.addListener((p) => {
  if (p.sender.id !== chrome.runtime.id || p.sender.origin !== `chrome-extension://${chrome.runtime.id}`) return p.disconnect();
  if (p.name === "popup") popup(p);
  else menu(p, p.name);
});

function menu(p, token) {
  const at = menus.get(token);
  if (!at || at.port) return p.disconnect(); // one page for one menu
  at.port = p;
  const page = (m) => chrome.tabs.sendMessage(at.tab, { token, ...m }, { documentId: at.document }).catch(() => {});
  p.onDisconnect.addListener(() => { menus.delete(token); page({ do: "close" }); });
  serve(p, () => at.site, (values) => page({ do: "fill", values }));
  p.onMessage.addListener((m) => { if (m.do === "size") page({ do: "size", height: m.height }); });
  at.first.then((v) => { if (menus.get(token) === at) p.postMessage(v); });
}

async function popup(p) {
  const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  const site = origin(tab?.url);
  serve(p, () => site, async (values, id) => {
    // the document that is there now, and only if it is still that site
    const [top] = await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ["find.js", "read.js", "page.js"] });
    const now = await chrome.tabs.get(tab.id);
    if (origin(now.url) !== site) return false;
    return chrome.tabs.sendMessage(tab.id, { do: "fill", values, id }, { documentId: top.documentId }).catch(() => false);
  });
  p.postMessage(site ? await ask({ do: "passwords.fits", origin: site }) : { ...(await ask({ do: "passwords.fits", origin: "https://commonty.invalid" })), site: null });
}

// what a person may do in either. The popup is gone when Commonty's own
// window came up to ask: the login is filled all the same, with nobody to tell
function serve(p, site, fill) {
  let there = true;
  p.onDisconnect.addListener(() => { there = false; });
  const say = (v) => { if (there) p.postMessage(v); };
  p.onMessage.addListener(async (m) => {
    if (m.do === "unlock") say(await ask({ do: "passwords.fits", origin: site() }, true));
    else if (m.do === "open") { await ask({ do: "passwords.open" }, true); if (there) p.disconnect(); }
    else if (m.do === "fill") {
      const v = await ask({ do: "passwords.fill", origin: site(), id: m.id, near: m.near === true }, true);
      if (!v.ok) say(v);
      else say({ filled: await fill(v.ok) !== false });
    }
  });
}

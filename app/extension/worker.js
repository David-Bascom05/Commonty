// The one part that speaks to the app (docs/design/extension.md, Where the
// keys are): it carries questions and answers and keeps no item. A login just
// sent is held in memory, never stored, until it is answered for or three
// minutes are over. The site is always the browser's own record of who is asking
// a worker in Chromium; in Firefox a page, which has them already
globalThis.importScripts?.("settings.js", "suffixes.js", "ownframe.js");
const { settings, notOn } = globalThis.chosen, { ownFrame } = globalThis.commonty;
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
    idle = setTimeout(rest, 25_000);
    port.postMessage({ n: id, person, ask: what });
  });
}

const rest = () => { if (!waiting.size && !sent.size) { port?.disconnect(); port = null; } };

const FILES = ["ownframe.js", "find.js", "read.js", "box.js", "details.js", "page.js", "sent.js", "pasted.js"];
// what fits a site; for a field that takes a code, the logins that have one
const fits = async (site, code, person = false) => {
  const v = await ask({ do: "passwords.fits", origin: site }, person);
  return code && v.ok ? { ...v, ok: { logins: v.ok.logins.filter((l) => l.code) } } : v;
};
// a new password, to be shown and filled after a press
const made = (symbols, person = false) => ask({ do: "passwords.make", length: 20, symbols }, person);
// a site where a person wants nothing offered, or a kind they want nowhere:
// only what they ask for themselves
const quiet = async (site, kind) => { const s = await settings(); return s.notOn.includes(new URL(site).host) || s.notKinds.includes(kind); };
// said of the page or of its frame, it holds for the frame
const either = (site, top, kind) => Promise.all([quiet(site, kind), quiet(top, kind)]).then((no) => no.includes(true));
const origin = (url) => { try { const o = new URL(url).origin; return /^https?:/.test(o) ? o : null; } catch { return null; } };
// the menus up now, by the token their frame made: where each belongs
const menus = new Map();
// by tab: the login just sent there, { site, user, password, token }, and
// the user name of a first step
const sent = new Map(), names = new Map();

// by tab: a login opened from the popup to be filled there, { id, code }, and
// one just filled whose code is asked for next, { id, site }. No secret in either
const going = new Map(), next = new Map();
const put = (map, tab, v, ms) => { clearTimeout(map.get(tab)?.end); map.set(tab, { ...v, end: setTimeout(() => map.delete(tab), ms) }); };
const drop = (map, tab) => { clearTimeout(map.get(tab)?.end); map.delete(tab); };
const filled = (tab, id, site, code) => {
  if (!code) return drop(next, tab);
  put(next, tab, { id, site }, 180_000);
};

// the page opened for a login has a field: filled once, if it is the site the
// app knows the login for and nobody has begun there; else the menu is there
async function arrived(tab, document, site) {
  const g = going.get(tab);
  while (g && going.get(tab) === g) {
    const wants = await chrome.tabs.sendMessage(tab, { do: "wants" }, { documentId: document }).catch(() => undefined);
    if (wants === undefined) return; // this page is gone: the next one says so itself
    if (wants?.touched) return drop(going, tab);
    if (!wants?.login) { await new Promise((r) => setTimeout(r, 400)); continue; }
    if (going.get(tab) !== g) return;
    drop(going, tab);
    const v = await ask({ do: "passwords.fill", origin: site, id: g.id, near: false }, true);
    if (!v.ok) return;
    const did = await chrome.tabs.sendMessage(tab, { do: "fill", alone: true, values: v.ok, send: (await settings()).signIn }, { documentId: document }).catch(() => false);
    if (did === true) { filled(tab, g.id, site, g.code && !wants.code); expect(tab, document, site); }
  }
}
const expect = async (tab, document, site) => { if (next.get(tab)?.site === site && !await quiet(site, "login")) chrome.tabs.sendMessage(tab, { do: "expect" }, { documentId: document }).catch(() => {}); };

// ---- a card's form in a payment company's frame on a shop's page ----
// Whose frame it is, and whose page, is the browser's record of the sender. A
// frame without an origin of its own (sandboxed) is nobody's: nothing
const framed = (from) => {
  const site = origin(from.origin), top = origin(from.tab?.url);
  return from.frameId > 0 && site?.startsWith("https:") && top?.startsWith("https:") && site !== top ? { site, top } : null;
};
const window0 = (tab, m) => chrome.tabs.sendMessage(tab, m, { frameId: 0 }).catch(() => false);
/** Whether the script in the window's page has that frame in sight, straight
 *  in it; with a token, the menu is put up there */
async function locate(at, document, menu = {}) {
  const n = crypto.randomUUID();
  if (await window0(at.tab, { do: "listen", n }) !== true) return false;
  if (await chrome.tabs.sendMessage(at.tab, { do: "point", n }, { documentId: document }).catch(() => false) !== true) return false;
  return await window0(at.tab, { do: "place", n, ...menu }) === true;
}
/** A frame's menu drawn by the script in the window's page, which may have no
 *  field of its own, and no script of ours yet */
const over = (menu, m) => chrome.scripting.executeScript({ target: { tabId: menu.tab, frameIds: [0] }, files: FILES }).then(() => locate(menu, menu.document, { token: m.token, at: m.at }), () => false);
const gathering = new Map();
/** The frames of that very site on that page that show parts of a card, in sight */
async function around(at) {
  const n = crypto.randomUUID(), here = [];
  gathering.set(n, (from, parts) => {
    const f = framed(from);
    if (from.tab.id === at.tab && f?.site === at.site && f.top === at.top && here.length < 10) here.push({ document: from.documentId, parts });
  });
  chrome.tabs.sendMessage(at.tab, { do: "who", n }).catch(() => {});
  await new Promise((r) => setTimeout(r, 300));
  gathering.delete(n);
  const seen = await Promise.all(here.map((h) => locate(at, h.document)));
  return here.filter((_, i) => seen[i]);
}
// to each frame what its own fields show
const only = (parts, v) => Object.fromEntries(Object.entries(v).filter(([k]) => parts.includes(k) || ((k === "month" || k === "year") && parts.some((p) => p.startsWith("expiry")))));

async function framedCard(at, token, id) {
  const frames = await around(at), parts = [...new Set(frames.flatMap((f) => f.parts))];
  if (!frames.some((f) => f.document === at.document)) return { filled: false };
  const v = await ask({ do: "passwords.detail", origin: at.site, inside: at.top, id, parts }, true);
  if (!v.ok) return v;
  // still there to be filled: the menu up, the same documents, in sight
  if (menus.get(token) !== at) return { filled: false };
  window0(at.tab, { do: "close", token });
  const did = await Promise.all(frames.map(async (f) => await locate(at, f.document) && await chrome.tabs.sendMessage(at.tab, { do: "part", values: only(f.parts, v.ok) }, { documentId: f.document }).catch(() => false)));
  return { filled: did.includes(true) };
}

// a page's frame, or the menu's own
chrome.runtime.onMessage.addListener((m, from, answer) => {
  if (from.id !== chrome.runtime.id || !from.tab) return;
  const at = { tabId: from.tab.id, documentIds: [from.documentId] };
  if (m.do === "field") {
    const site = origin(from.origin);
    chrome.scripting.executeScript({ target: at, files: FILES }).then(() => {
      if (!site || !ownFrame(site, origin(from.tab.url))) return;
      expect(from.tab.id, from.documentId, site);
      if (from.frameId === 0) return arrived(from.tab.id, from.documentId, site);
    }).catch(() => {});
  } else if (m.do === "menu" && m.framed === true) {
    const f = framed(from);
    if (!f) { answer(false); return; }
    const menu = { tab: from.tab.id, document: from.documentId, ...f, details: "card", asked: false };
    menu.look = (person) => Promise.all([quiet(f.site, "card"), quiet(f.top, "card")]).then((no) => no.includes(true) ? { why: "quiet" } : kept(f.site, "card", person));
    menu.first = menu.look(false);
    menus.set(m.token, menu);
    menu.first.then(async (v) => {
      let up = v.ok ? v.ok.details.length > 0 : v.why === "locked" || v.why === "closed";
      up &&= await over(menu, m);
      if (!up) menus.delete(m.token);
      answer(up);
    });
    return true;
  } else if (m.do === "shut") {
    const at = menus.get(m.token);
    if ((at?.top || at?.held) && at.document === from.documentId) window0(at.tab, { do: "close", token: m.token });
  } else if (m.do === "here") {
    gathering.get(m.n)?.(from, m.parts);
  } else if (m.do === "menu") {
    const site = from.origin, top = origin(from.tab.url);
    // a card in a frame of another name is asked about by both (framed)
    if (!origin(site) || !ownFrame(site, top, ...m.up ?? []) || (m.details && site !== top)) { answer(false); return; }
    // asked while the menu's page loads, which draws nothing until there is
    // something to show
    const code = m.code === true;
    // in Firefox the window's page draws it (seenBy)
    const held = ASKS && from.frameId !== 0;
    // a frame of another address than the page's: said before it is filled
    const frame = site !== top ? new URL(site).host : null;
    const make = m.fresh === true;
    const details = m.details === "card" || m.details === "address" ? m.details : null;
    // the login just filled here, whose code this is: that one alone
    const of = code && next.get(from.tab.id)?.site === site ? next.get(from.tab.id).id : null;
    if (of) drop(next, from.tab.id);
    // on a site to be left alone the app is not asked
    // the site waits for a passkey, to be offered here: only in the window's own page
    const wants = !code && !make && !details && from.frameId === 0 && m.passkey ? asked1(m.passkey) : null;
    // asked again after an unlock: what is not to be offered is left out then too
    // a right-click is a person asking, on a site to be left alone too; a
    // kind they turned off stays off
    const quietHere = (kind) => m.asked === true ? settings().then((s) => s.notKinds.includes(kind)) : either(site, top, kind);
    const look = (person) => Promise.all([quietHere(make ? "new" : details ?? "login"), quietHere("passkey")]).then(async ([no, noKeys]) => {
      if (wants && !noKeys) return withKeys(site, wants, person, no);
      if (no) return { why: "quiet" };
      if (make) return made(true, person);
      if (details) return kept(site, details, person);
      const v = await fits(site, code, person), its = of && v.ok ? v.ok.logins.filter((l) => l.id === of) : [];
      return its.length ? { ...v, ok: { logins: its } } : v;
    }).then((v) => !frame || !v.ok ? v : { ...v, frame, ok: v.ok.logins ? { ...v.ok, logins: v.ok.logins.map((l) => ({ ...l, frame })) } : v.ok });
    const first = look(false);
    menus.set(m.token, { tab: from.tab.id, document: from.documentId, site, frame, held, code, make, details, wants, look, first, asked: m.asked === true });
    first.then(async (v) => {
      let up = m.asked === true || (v.ok ? make || (v.ok.details ?? v.ok.logins).length > 0 || v.ok.passkeys?.length > 0 : v.why === "locked" || v.why === "closed");
      if (up && held) up = await over(menus.get(m.token), m);
      if (!up) menus.delete(m.token);
      answer(up);
    });
    return true;
  } else if (m.do === "sent") {
    if (origin(from.origin) && ownFrame(from.origin, origin(from.tab.url), ...m.up ?? [])) {
      const { origin: site, tab } = from;
      if (m.asked === true) login(tab.id, site, String(m.user), String(m.password), true);
      else either(site, origin(tab.url), "save").then((no) => { if (!no) login(tab.id, site, String(m.user), String(m.password)); });
    }
  } else if (m.do === "pasted") {
    if (origin(from.origin) && ownFrame(from.origin, origin(from.tab.url), ...m.up ?? [])) {
      const { origin: site, tab, documentId } = from;
      either(site, origin(tab.url), "paste").then((no) => { if (!no) pasted(tab.id, { site, document: documentId, n: String(m.n) }, String(m.text)); });
    }
  } else if (m.do === "passkey") {
    passkeys(m, from).then(answer);
    return true;
  } else if (m.do === "passkey-stop") {
    const k = keys.get(from.tab.id);
    if (k && k.document === from.documentId && k.ask.n === m.n) unasked(from.tab.id, k);
  } else if (m.do === "closed") {
    menus.delete(m.token);
    // taken away by the page: as a no
    const [tab, k] = [...keys].find(([, k]) => k.token === m.token) ?? [];
    if (k && tab === from.tab.id) unasked(tab, k);
  }
  // for the menu alone: the app is not asked, nor told
  else if (m.do === "typed") menus.get(m.token)?.port?.postMessage({ typed: String(m.text) });
  else if (m.do === "key") menus.get(m.token)?.port?.postMessage({ key: m.key });
});

// ---- the browser's right-click menu, on a field ----
const CLICKS = { login: "Fill a login", new: "New password", save: "Save this login" };
chrome.runtime.onInstalled.addListener(() => chrome.contextMenus.removeAll(() => {
  for (const [id, title] of Object.entries(CLICKS)) chrome.contextMenus.create({ id, title, contexts: ["editable"], documentUrlPatterns: ["http://*/*", "https://*/*"] });
}));
chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (!CLICKS[info.menuItemId] || !tab?.id) return;
  const save = info.menuItemId === "save";
  let did = false;
  try {
    const [f] = await chrome.scripting.executeScript({ target: { tabId: tab.id, frameIds: [info.frameId ?? 0] }, files: FILES });
    did = await chrome.tabs.sendMessage(tab.id, save ? { do: "save" } : { do: "offer", as: info.menuItemId }, { documentId: f.documentId });
  } catch { /* a page that no extension may touch: as a field that is not one */ }
  if (did === true) return;
  // a frame of another site, or no field to fill: said, not passed over
  if (save) { if (origin(tab.url)) login(tab.id, origin(tab.url), "", "", true); }
  else chrome.action.openPopup?.().catch(() => { /* its window is not in front any more */ });
});

// Firefox alone has a page here, not a worker, and no word of its own on what
// lies over what: before a press in a menu or a question counts, the page it is
// in is asked (box.js): the window's page, as a frame cannot tell what lies over itself
const ASKS = typeof document !== "undefined";
const seenBy = (p, tab, token, target) => !ASKS ? p : {
  onDisconnect: p.onDisconnect, postMessage: (m) => p.postMessage(m), disconnect: () => p.disconnect(),
  onMessage: { addListener: (f) => p.onMessage.addListener(async (m) => {
    if (m.do === "size" || await chrome.tabs.sendMessage(tab, { do: "clear", token }, target).catch(() => false) === true) f(m);
  }) },
};

// the extension's own pages: the menu, and the popup
chrome.runtime.onConnect.addListener((p) => {
  if (p.sender.id !== chrome.runtime.id || p.sender.origin !== location.origin) return p.disconnect();
  if (p.name === "popup") popup(p);
  else if (p.name.startsWith("keep:")) keep(p, p.name.slice(5));
  else if (p.name.startsWith("passkey:")) passkey(p, p.name.slice(8));
  else menu(p, p.name);
});

function menu(p, token) {
  const at = menus.get(token);
  if (!at || at.port) return p.disconnect(); // one page for one menu
  p = at.port = seenBy(p, at.tab, token, at.top || at.held ? { frameId: 0 } : { documentId: at.document });
  const page = async (m) => {
    // still in sight there, before the form in it is asked or filled
    if (at.held && ["wants", "parts", "fill", "details"].includes(m.do) && await locate(at, at.document) !== true) return null;
    if ((at.top || at.held) && ["size", "close"].includes(m.do)) window0(at.tab, { token, ...m });
    return chrome.tabs.sendMessage(at.tab, { token, ...m }, { documentId: at.document }).catch(() => {});
  };
  p.onDisconnect.addListener(() => { menus.delete(token); page({ do: "close" }); });
  // after a person's Unlock; one switched off meanwhile goes, and one that has nothing left to offer
  const look = async () => {
    const v = await (at.first = at.look(true));
    if ((v.why === "quiet" && !at.asked) || v.ok?.passkeys?.length === 0 && !v.ok.logins.length) page({ do: "close" });
    return v;
  };
  if (at.make) making(p, page, at.first, look);
  else if (at.details) detailing(p, page, at.site, at.details, look, at.top && ((id) => framedCard(at, token, id)));
  else {
    serve(p, () => at.site, at.code, page, { tab: at.tab, document: () => at.document, framed: at.frame !== null }, look);
    if (at.wants) signing(p, page, at);
  }
  p.onMessage.addListener((m) => {
    if (m.do === "size") page({ do: "size", height: m.height });
    else if (m.do === "never") notOn(new URL(at.top ?? at.site).host, true).then(() => page({ do: "close" }));
  });
  at.first.then((v) => { if (menus.get(token) === at) p.postMessage({ ...v, asked: at.asked }); });
}

// the pictures in sight on the tab's page, while it is that site's still
async function pictures(tab, site) {
  try {
    const [f] = await chrome.scripting.executeScript({ target: { tabId: tab }, files: ["pictures.js"] });
    if (origin((await chrome.tabs.get(tab)).url) !== site || !Array.isArray(f.result)) return [];
    return f.result.map(({ wide, high, dots }) => ({ wide: Number(wide), high: Number(high), dots: String(dots) }));
  } catch { return []; } // a page that no extension may touch
}

async function popup(p) {
  const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  const site = origin(tab?.url);
  let top = null, found = [], here = [], picture = null;
  // over a page that is no site: only whether the app is open
  const look = async (person) => {
    const v = site ? await fits(site, false, person) : { ...(await fits("https://commonty.invalid", false, person)), site: null };
    here = v.ok?.logins ?? [];
    return site ? { ...v, host: new URL(site).host } : v;
  };
  const say = (v) => { try { p.postMessage(v); } catch { /* the popup is gone */ } };
  const page = async (m) => {
    // the document that is there now, and only if it is still that site
    top ??= (await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: FILES }))[0].documentId;
    if (origin((await chrome.tabs.get(tab.id)).url) !== site) return null;
    return chrome.tabs.sendMessage(tab.id, m, { documentId: top }).catch(() => null);
  };
  p.onMessage.addListener(async (m) => {
    if (m.do === "make") {
      const [v, wants] = await Promise.all([ask({ do: "passwords.make", length: Number(m.length), digits: m.digits === true, symbols: m.symbols === true, ...m.words && { words: Number(m.words) } }),
        site ? page({ do: "wants", fresh: true }).catch(() => null) : null]);
      say({ ...v, made: m.n, field: wants?.fresh === true });
    } else if (m.do === "copied" || m.do === "put") {
      // the one shown there; the app keeps it a while, if it made it
      const now = String(m.password);
      if (m.do === "copied") {
        const v = await ask({ do: "passwords.used", password: now, copy: true });
        say(v.why === "locked" || v.why === "closed" || v.why === "away" ? v : { copy: "made", did: !v.why && !v.error, front: v.why === "front", error: v.error });
        return;
      }
      ask({ do: "passwords.used", password: now });
      say({ put: await page({ do: "fill", fresh: true, values: { fresh: now } }).catch(() => null) === true });
    } else if (m.do === "strong") {
      say({ ...(await made(true)), add: "strong" });
    } else if (m.do === "folders") {
      if (site) say({ add: "folders", folders: (await ask({ do: "passwords.folders", origin: site })).ok?.folders ?? [] });
    } else if (m.do === "add") {
      // typed in the popup, for the site it was opened over
      if (!site) return;
      const it = { user: String(m.user).trim(), password: String(m.password) };
      const is = await ask({ do: "passwords.known", origin: site, ...it });
      const no = is.ok?.state === "same" ? (it.user ? "There is a login for this user name already. Look at it in Commonty" : "This login is saved already") : is.ok?.state === "changed" && it.user ? "There is a login for this user name already. Change it in Commonty" : null;
      if (!is.ok || no) return say({ ...is, ok: undefined, ...(no && { error: no }), add: "saved" });
      const v = await ask({ do: "passwords.keep", origin: site, ...it, name: String(m.name), id: null, ...(m.folder && { folder: String(m.folder) }) });
      if (v.why || v.error) return say({ ...v, add: "saved" });
      ask({ do: "passwords.used", password: it.password }); // one it made is kept a while, as elsewhere
      say({ add: "saved", did: true });
      say(await look(false));
    } else if (m.do === "find") {
      const text = String(m.text);
      const v = await ask({ do: "passwords.find", text, ...(site && { origin: site }) });
      if (v.ok) found = v.ok.logins;
      // locked or closed meanwhile: the popup's own answer, not the search's
      say(v.why === "locked" || v.why === "closed" ? v : { ...v, found: text });
    } else if (m.do === "go") {
      // the website the app told for it, in a tab of its own
      const l = found.find((l) => l.id === m.id);
      if (!origin(l?.site)) return void await ask({ do: "passwords.open" }, true);
      const { id } = await chrome.tabs.create({ url: l.site });
      // not without encryption: that takes a press that has been told so
      if (l.site.startsWith("https:")) put(going, id, { id: l.id, code: l.code === true }, 30_000);
    } else if (m.do === "picture") {
      const l = [...found, ...here].find((l) => l.id === m.id && !l.other);
      if (!l || l.code || l.asks || l.open) return;
      picture = null;
      for (const p of await pictures(tab.id, site)) {
        const v = await ask({ do: "passwords.picture", origin: site, id: l.id, ...p });
        if (!v.ok) return say(v);
        if (v.ok.read !== true) continue;
        picture = { id: l.id, ...p };
        return say({ picture: l.id, is: v.ok });
      }
      say({ picture: l.id, is: null });
    } else if (m.do === "keepPicture") {
      // the very picture whose names were shown, not the page as it is by now
      if (picture?.id !== m.id) return;
      const p = picture;
      picture = null;
      const v = await ask({ do: "passwords.picture", origin: site, ...p, keep: true });
      if (!v.ok) return say(v);
      say(await look(false));
      say({ copy: "added", did: true });
    } else if (m.do === "more" || m.do === "field") {
      const l = [...found, ...here].find((l) => l.id === m.id), of = l?.other ? origin(l.site) : site;
      if (!of || l.asks || !l.more) return;
      const v = await ask(m.do === "more" ? { do: "passwords.more", origin: of, id: l.id } : { do: "passwords.copyField", origin: of, id: l.id, at: Number(m.at) });
      if (v.why === "locked" || v.why === "closed" || v.why === "away") return say(v);
      if (m.do === "more" && v.ok) return say({ more: l.id, is: v.ok });
      say({ copy: "field", did: !v.why && !v.error, front: v.why === "front", error: v.error });
    } else if (m.do === "copy") {
      // one the app told of, by the site it told: this one, or the login's own
      const l = [...found, ...here].find((l) => l.id === m.id), of = l?.other ? origin(l.site) : site;
      const what = m.what === "code" ? "code" : "password";
      if (!of || l.asks) return say({ copy: what });
      // by the app, which takes it away again: it does not come here, and no
      // page gets it
      const v = await ask({ do: "passwords.copy", origin: of, id: l.id, what });
      say(v.why === "locked" || v.why === "closed" || v.why === "away" ? v : { copy: what, did: !v.why && !v.error, front: v.why === "front", error: v.error });
    }
  });
  serve(p, () => site, false, page, { tab: tab?.id, document: () => top }, look);
  say(await look(false));
}

// what a person may do in either; `page` sends to the site's own frame. The
// popup is gone when Commonty's own window came up to ask: the login is filled
// all the same, with nobody to tell
function serve(p, site, code, page, at, look = (person) => fits(site(), code, person)) {
  let there = true;
  p.onDisconnect.addListener(() => { there = false; });
  const say = (v) => { if (there) p.postMessage(v); };
  p.onMessage.addListener(async (m) => {
    if (m.do === "unlock") say(await look(true));
    else if (m.do === "open") { await ask({ do: "passwords.open" }, true); if (there) p.disconnect(); }
    else if (m.do === "fill") {
      // only what the form there takes: a password for a page that asks for
      // a code never leaves the app
      const wants = await page({ do: "wants" }).catch(() => null);
      if (!wants) return say({ filled: false });
      const of = { origin: site(), id: m.id, near: m.near === true };
      const values = {};
      for (const what of [wants.login && "fill", wants.code && "code"].filter(Boolean)) {
        const v = await ask({ do: `passwords.${what}`, ...of }, true);
        // a login without codes still fills its name and password
        if (v.ok) Object.assign(values, v.ok);
        else if (what === "fill" || !wants.login) return say(v);
      }
      // sent by itself only where the address a person sees is the form's
      const did = await page({ do: "fill", values, send: !at.framed && (await settings()).signIn }) === true;
      if (did && wants.login) {
        drop(going, at.tab);
        filled(at.tab, m.id, site(), m.code === true && !wants.code);
        expect(at.tab, at.document(), site());
      }
      say({ filled: did });
    }
  });
}

// the menu under a field for a new password: the one shown is the one filled
function making(p, page, first, look) {
  let now = null;
  const say = (v) => { now = v.ok?.password ?? null; p.postMessage(v); };
  first.then((v) => { now = v.ok?.password ?? null; });
  p.onMessage.addListener(async (m) => {
    if (m.do === "unlock") say(await look());
    else if (m.do === "open") { await ask({ do: "passwords.open" }, true); p.disconnect(); }
    else if (m.do === "another") say(await made(m.symbols !== false, true));
    else if (m.do === "use" && now) {
      // the app keeps it a while, whether or not the login is saved in the
      // end. The form does not wait for that, nor is anyone asked to unlock
      ask({ do: "passwords.used", password: now });
      p.postMessage({ filled: await page({ do: "fill", values: { fresh: now } }) === true });
    }
  });
}

// the cards or addresses kept, by name
const kept = (site, kind, person = false) => ask({ do: "passwords.details", origin: site, kind }, person);

// the menu under a field of a card or an address: only the parts the form
// shows are asked for, and the app asks the person every time
function detailing(p, page, site, kind, look, framed) {
  let there = true;
  p.onDisconnect.addListener(() => { there = false; });
  const say = (v) => { if (there) p.postMessage(v); };
  p.onMessage.addListener(async (m) => {
    if (m.do === "unlock") say(await look());
    else if (m.do === "open") { await ask({ do: "passwords.open" }, true); if (there) p.disconnect(); }
    else if (m.do === "detail" && framed) say(await framed(m.id));
    else if (m.do === "detail") {
      const wants = await page({ do: "parts" });
      if (wants?.kind !== kind) return say({ filled: false });
      const v = await ask({ do: "passwords.detail", origin: site, id: m.id, parts: wants.parts }, true);
      say(v.ok ? { filled: await page({ do: "details", values: v.ok }) === true } : v);
    }
  });
}

// ---- a login just sent: is it new, and shall it be kept? ----

const known = (s, person = false) => ask({ do: "passwords.known", origin: s.site, user: s.user, password: s.password }, person);
const forget = (tab) => {
  clearTimeout(sent.get(tab)?.end);
  sent.delete(tab);
  if (!sent.size) chrome.tabs.onUpdated.removeListener(loaded);
};

// `asked`: by a person's right-click, who is answered whatever comes of it
async function login(tab, site, user, password, asked = false) {
  unwarned(tab); // sent all the same: the person has decided
  // the first step of two: its user name is the second's
  if (!password && !asked) return void names.set(tab, { site, user });
  const first = names.get(tab);
  names.delete(tab);
  if (!user && first?.site === site) user = first.user;
  const old = sent.get(tab);
  if (old?.password === password && (!asked || old.port)) return; // sent twice over
  if (old?.port) chrome.tabs.sendMessage(tab, { do: "close", token: old.token }, { documentId: old.document }).catch(() => {});
  forget(tab);
  const s = { site, user, password, asked, token: crypto.randomUUID(), end: setTimeout(() => forget(tab), 180_000) };
  sent.set(tab, s);
  s.first = password ? await known(s) : { error: "No password is typed in here" };
  const asks = asked || (s.first.ok ? s.first.ok.state !== "same" : s.first.why === "locked" || s.first.why === "closed");
  if (sent.get(tab) !== s) return;
  if (!asks) return forget(tab);
  // on the page as it is, and again on the one the sign-in leads to
  chrome.tabs.onUpdated.addListener(loaded);
  bar(tab);
}

function loaded(tab, change) { if (change.status === "complete" && sent.has(tab)) bar(tab); }
chrome.tabs.onRemoved.addListener((tab) => { forget(tab); names.delete(tab); drop(going, tab); drop(next, tab); });

async function bar(tab) {
  const s = sent.get(tab);
  if (!s?.first || s.port) return;
  try {
    const [top] = await chrome.scripting.executeScript({ target: { tabId: tab }, files: ["box.js"] });
    // asked for twice at once (the app has answered, the page is ready): one
    // question, or the second, empty, would lie over the first
    if (s.port || s.putting === top.documentId) return;
    s.document = s.putting = top.documentId;
    await chrome.tabs.sendMessage(tab, { do: "bar", token: s.token }, { documentId: top.documentId });
  } catch { /* a page that no extension may touch: asked on the next */ }
}

function keep(p, token) {
  const [on, w] = [...pastes].find(([, w]) => w.token === token) ?? [];
  if (w) return warn(p, on, w);
  const [tab, s] = [...sent].find(([, s]) => s.token === token) ?? [];
  if (!s || s.port) return p.disconnect();
  p = s.port = seenBy(p, tab, token, { documentId: s.document });
  const page = (m) => chrome.tabs.sendMessage(tab, { token, ...m }, { documentId: s.document }).catch(() => {});
  p.onDisconnect.addListener(() => { if (s.port === p) s.port = s.putting = null; });
  // nothing left to ask: gone by itself
  const say = (v) => { if (v.ok?.state === "same") setTimeout(() => { if (sent.get(tab) === s) end(); }, s.user ? 4000 : 1800); s.first = v; if (s.port === p) p.postMessage({ ...v, user: s.user, host: new URL(s.site).hostname.replace(/^www\./, "") }); };
  const end = () => { forget(tab); page({ do: "close" }); };
  const look = async (person) => { const v = await known(s, person); if (v.ok?.state === "same" && !s.asked) end(); else say(v); };
  p.onMessage.addListener(async (m) => {
    if (m.do === "size") page({ do: "size", height: m.height });
    else if (m.do === "no") end();
    else if (m.do === "never") { notOn(new URL(s.site).host, true); end(); }
    else if (m.do === "unlock" || m.do === "again") look(true);
    else if (m.do === "open") ask({ do: "passwords.open" }, true);
    else if (m.do === "keep") {
      const v = await ask({ do: "passwords.keep", origin: s.site, user: String(m.user ?? ""), password: s.password, name: String(m.name ?? ""), id: m.id ?? null,
        // one the app named: an app from before does not know the word
        ...(s.first.ok?.folders?.some((f) => f.id === m.folder) && { folder: m.folder }) }, true);
      if (v.error) return say(v);
      forget(tab);
      if (s.port === p) p.postMessage({ done: true });
      setTimeout(() => page({ do: "close" }), 1800);
    }
  });
  say(s.first);
}

// ---- a password pasted that is kept for another site ----

// by tab: { site, document, n, token, of }: where, and whose it is. Never the
// password: it goes to the app, and is not held
const pastes = new Map();
const unwarned = (tab) => {
  const s = pastes.get(tab);
  pastes.delete(tab);
  if (s?.top) chrome.tabs.sendMessage(tab, { do: "close", token: s.token }, { documentId: s.top }).catch(() => {});
};
async function pasted(tab, at, text) {
  unwarned(tab);
  const s = { ...at, token: crypto.randomUUID() };
  pastes.set(tab, s);
  // locked, closed or away: no word of it, as nobody asked for anything
  s.of = (await ask({ do: "passwords.elsewhere", origin: s.site, password: text })).ok?.of;
  if (pastes.get(tab) !== s) return;
  if (!s.of) return void pastes.delete(tab);
  try {
    const [top] = await chrome.scripting.executeScript({ target: { tabId: tab }, files: ["box.js"] });
    if (pastes.get(tab) !== s || origin((await chrome.tabs.get(tab)).url) === null) return;
    s.top = top.documentId;
    await chrome.tabs.sendMessage(tab, { do: "bar", token: s.token }, { documentId: s.top });
  } catch { pastes.delete(tab); }
}
chrome.tabs.onRemoved.addListener((tab) => pastes.delete(tab));

function warn(p, tab, s) {
  if (s.port) return p.disconnect();
  p = s.port = seenBy(p, tab, s.token, { documentId: s.top });
  const page = (m) => chrome.tabs.sendMessage(tab, { token: s.token, ...m }, { documentId: s.top }).catch(() => {});
  const end = () => { if (pastes.get(tab) === s) unwarned(tab); };
  p.onDisconnect.addListener(() => { if (pastes.get(tab) === s) pastes.delete(tab); });
  p.onMessage.addListener(async (m) => {
    if (m.do === "size") page({ do: "size", height: m.height });
    else if (m.do === "no") end();
    else if (m.do === "out") {
      const did = await chrome.tabs.sendMessage(tab, { do: "unpaste", n: s.n }, { documentId: s.document }).catch(() => false);
      p.postMessage({ out: did === true });
    }
  });
  p.postMessage({ of: s.of, host: new URL(s.site).host });
}

// ---- a site that asks for a passkey ----

// by tab: the one request being asked about. Its site is the browser's own
// record of who sent it; of what the page says, whose passkey it wants (`rp`)
// is held against that site by the app, and nothing else is believed
const keys = new Map();
const told = (tab, k, v) => chrome.tabs.sendMessage(tab, { do: "passkey-answer", n: k.ask.n, answer: v }, { documentId: k.document }).catch(() => {});
// not by us: the browser's own window comes up
const unasked = (tab, k, v = null) => {
  if (keys.get(tab) !== k) return;
  keys.delete(tab);
  told(tab, k, v);
  chrome.tabs.sendMessage(tab, { do: "close", token: k.token }, { documentId: k.document }).catch(() => {});
};

const asked1 = (m) => ({ n: m.n, rp: String(m.rp), allow: Array.isArray(m.allow) ? m.allow.map(String) : [], challenge: String(m.challenge), verify: m.verify === true });
const keysFor = (site, a, person = false) => ask({ do: "passwords.passkeys", origin: site, rp: a.rp, allow: a.allow }, person);
const signed = (site, a, l) => ask({ do: "passwords.passkey", origin: site, rp: a.rp, allow: a.allow, challenge: a.challenge, verify: a.verify, id: l.id, passkey: l.passkey }, true);

// the menu of a field where the site takes a passkey too: those first
// alone where a person wants no logins offered
async function withKeys(site, a, person, alone) {
  const v = alone ? { ok: { logins: [] } } : await fits(site, false, person);
  if (!v.ok) return v;
  const k = await keysFor(site, a, person);
  if (alone && k.why) return k;
  return { ...v, ok: { logins: v.ok.logins, passkeys: (k.ok?.logins ?? []).map((l) => ({ ...l, asks: l.asks || a.verify })) } };
}
function signing(p, page, at) {
  let busy = false;
  p.onMessage.addListener(async (m) => {
    if (m.do !== "sign" || busy) return;
    const l = (await at.first).ok?.passkeys?.[m.i];
    // the request as it stands now: a site may have made a new one since
    const now = await chrome.tabs.sendMessage(at.tab, { do: "passkey-under" }, { documentId: at.document }).catch(() => null);
    if (!l || !now) return void page({ do: "close" });
    busy = true;
    const a = asked1(now), v = await signed(at.site, a, l);
    busy = false;
    if (v.ok) { told(at.tab, { ask: a, document: at.document }, v.ok); page({ do: "close" }); }
    else try { p.postMessage(v); } catch { /* the menu is gone */ }
  });
}

async function passkeys(m, from) {
  const site = origin(from.origin), tab = from.tab.id;
  if (!site || from.frameId !== 0 || site !== origin(from.tab.url) || await quiet(site, "passkey")) return false;
  const ask1 = asked1(m);
  const make = m.make === true && { handle: String(m.handle), user: String(m.user), display: String(m.display) };
  const from1 = Date.now();
  const v = await (make ? ask({ do: "passwords.newPasskey", origin: site, rp: ask1.rp, user: make.user, have: ask1.allow }) : keysFor(site, ask1));
  // later than the page has its no (bridge.js): nothing comes up after it
  if (!(make ? v.ok : v.ok?.logins.length) || Date.now() - from1 > 500) return false;
  const old = keys.get(tab);
  if (old) unasked(tab, old);
  const k = { site, document: from.documentId, token: crypto.randomUUID(), ask: ask1, logins: v.ok.logins, make, into: v.ok.into };
  keys.set(tab, k);
  try {
    await chrome.scripting.executeScript({ target: { tabId: tab, documentIds: [k.document] }, files: ["box.js"] });
    await chrome.tabs.sendMessage(tab, { do: "bar", passkey: true, token: k.token }, { documentId: k.document });
    return keys.get(tab) === k;
  } catch {
    if (keys.get(tab) === k) keys.delete(tab);
    return false;
  }
}
chrome.tabs.onRemoved.addListener((tab) => keys.delete(tab));

function passkey(p, token) {
  const [tab, k] = [...keys].find(([, k]) => k.token === token) ?? [];
  if (!k || k.port) return p.disconnect();
  p = k.port = seenBy(p, tab, token, { documentId: k.document });
  const say = (v) => { try { p.postMessage(v); } catch { /* the question is gone */ } };
  p.onDisconnect.addListener(() => unasked(tab, k));
  p.onMessage.addListener(async (m) => {
    if (m.do === "size") chrome.tabs.sendMessage(tab, { do: "size", token, height: m.height }, { documentId: k.document }).catch(() => {});
    else if (m.do === "no") unasked(tab, k);
    else if (m.do === "make" && k.make && !k.signing) {
      k.signing = true;
      const { rp, allow, challenge, verify } = k.ask;
      const v = await ask({ do: "passwords.makePasskey", origin: k.site, rp, have: allow, challenge, verify, ...k.make, id: k.into?.id ?? "new" }, true);
      k.signing = false;
      if (v.ok) unasked(tab, k, v.ok);
      else say({ error: v.why === "closed" ? "Passwords is closed: open it in Commonty" : v.error ?? "The Commonty app is not running", make: true });
    } else if (m.do === "sign" && !k.make && !k.signing) {
      const l = k.logins[m.i];
      if (!l) return;
      k.signing = true;
      const v = await signed(k.site, k.ask, l);
      k.signing = false;
      if (v.ok) unasked(tab, k, v.ok);
      else say({ error: v.why === "closed" ? "Passwords is closed: open it in Commonty" : v.error ?? "The Commonty app is not running" });
    }
  });
  const host = new URL(k.site).hostname.replace(/^www\./, "");
  if (k.make) return say({ make: true, user: k.make.user || k.make.display, into: k.into?.name ?? null, verify: k.ask.verify || k.into?.asks === true, host: k.ask.rp, by: new URL(k.site).hostname }); // the name it is for, which the app has held against the site
  say({ logins: k.logins.map(({ name, user, asks }) => ({ name, user, asks })), verify: k.ask.verify, host });
}

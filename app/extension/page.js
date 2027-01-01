// In a frame that has a field: the menu brought up when a person chooses a
// login field, and the values put in after they press one. It never holds a
// secret before that press. What is typed is read only in a user name's field,
// while the menu is up, to narrow it
if (!globalThis.commonty.page) {
  const { find, read, clear, sight, box, ours, sends, detail, within, under } = globalThis.commonty;
  let open = null; // the menu up now: { field, token, close }
  let tabbed = -Infinity;

  // only in a frame of the page's own site, all the way up (ownframe.js; the worker
  // holds it against the shared hosts too): a frame
  // of another site is not offered a login
  const own = (() => { try { return [...(location.ancestorOrigins ?? [])].every((o) => under(location.origin, o)) && location.origin !== "null"; } catch { return false; } })();

  // a frame of another site in the window's own page: a payment company's. It
  // is offered cards, and nothing else (extension.md, Cards and addresses)
  const framed = (() => {
    try {
      const up = [...location.ancestorOrigins];
      return up.length === 1 && location.protocol === "https:" && up[0].startsWith("https:") && up[0] !== location.origin && location.origin !== "null" ? up[0] : null;
    } catch { return null; }
  })();

  // Firefox: a frame cannot tell what lies over itself. So its menu too is drawn
  // by the script in the window's page, which can (box.js): only straight in that
  const held = !("isVisible" in IntersectionObserverEntry.prototype) && window !== top;
  const parentOf = (() => { try { return framed ?? (held && own && location.ancestorOrigins.length === 1 ? location.ancestorOrigins[0] : null); } catch { return null; } })();

  /** The login form a field is in, as found now: its elements, `code` one for each box */
  const form = (field, fresh = false, is = () => true) => {
    const { fields, at } = read(document);
    for (const g of find(fields)) {
      if (!["login", "name", "code", "signup", "change"].includes(g.kind)) continue;
      const of = (role) => (g.fields[role] ?? []).map(at);
      const f = { username: of("username")[0], password: of("password")[0], code: of("code"), fresh: [...of("newPassword"), ...of("again")] };
      // a field for a new password takes a made one, and nothing kept
      if (fresh ? f.fresh.length : field && f.fresh.includes(field)) return { code: [], fresh: f.fresh };
      if (fresh || g.kind === "signup") continue; // no login yet to fill
      f.fresh = [];
      if ((!field || f.username === field || f.password === field || f.code.includes(field)) && is(f)) return f;
    }
    return null;
  };

  /** The card or the address a field is part of, as found now: the elements in sight, by what they are */
  const details = (field) => {
    const { fields, at } = read(document);
    for (const g of find(fields)) {
      if (g.kind !== "card" && g.kind !== "address") continue;
      const parts = Object.fromEntries(Object.entries(g.fields).map(([role, ids]) => [role, at(ids[0])]));
      if (field ? !Object.values(parts).includes(field) : g.kind !== "card") continue;
      // what a person cannot see is neither asked for nor filled
      return { kind: g.kind, parts: Object.fromEntries(Object.entries(parts).filter(([, e]) => clear(e, ours))) };
    }
    return null;
  };

  // the field a person right-clicked, which has the focus then
  const active = () => {
    const a = within(document.activeElement);
    return a?.localName === "input" || a?.localName === "textarea" ? a : null;
  };
  /** The login a person says this field is part of, where the finder saw none:
   *  a password field, and the text field before it in the same form */
  const byHand = (field) => {
    const { fields, at } = read(document);
    const me = fields.find((x) => at(x.id) === field);
    const near = me ? fields.filter((x) => x.group === me.group && x.shown && !x.off && x.tag === "input") : [];
    const secret = (x) => x.type === "password";
    const f = { code: [], fresh: [] };
    if (field.type === "password") {
      const user = near.filter((x) => !secret(x) && x.id < me.id).at(-1);
      return { ...f, password: field, username: user && at(user.id) };
    }
    const pass = near.find((x) => secret(x) && x.id > me.id);
    return { ...f, username: field, password: pass && at(pass.id) };
  };
  // what to fill from a field; `as` is what a person chose for it with a
  // right-click: "login" or "new", whatever the finder took it for
  const formOf = (field, as) => {
    const f = form(field);
    if (as === "new") return f?.fresh.length ? f : { code: [], fresh: [field] };
    return as && (!f || f.fresh.length) ? byHand(field) : f;
  };

  const close = () => open?.close();

  const show = (field, token, as, r = field.getBoundingClientRect()) => {
    const width = Math.min(Math.max(r.width, 300), 400);
    const below = innerHeight - r.bottom > 220 || r.top < 220;
    const css = { width: `${width}px`, left: `${Math.max(8, Math.min(r.left, innerWidth - width - 8))}px`, ...(below ? { top: `${r.bottom + 6}px` } : { bottom: `${innerHeight - r.top + 6}px` }) };
    open = { field, as, ...box("menu.html", token, css, below ? "top" : "bottom", () => { open = null; }, field) };
  };

  const fresh = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join(""); // not randomUUID: a page over http has none

  // a menu that the window's page draws, for the field here
  const there = async (field, token, as, m) => {
    const r = field.getBoundingClientRect();
    open = { field, token, as, there: true, close: () => { open = null; chrome.runtime.sendMessage({ do: "shut", token }).catch(() => {}); } };
    const up = await chrome.runtime.sendMessage({ do: "menu", token, ...m, at: { x: r.x, y: r.y, width: r.width, height: r.height } }).catch(() => null);
    if (up !== true && open?.token === token) open = null;
  };

  // in a payment company's frame, often no higher than its one field: the
  // menu is drawn by the script in the window's page, under the frame
  const offerCard = async (field) => {
    if (open?.field === field || details(field)?.kind !== "card") return;
    close();
    await there(field, fresh(), undefined, { framed: true });
  };

  // in the window's page: which frame is it that speaks to the worker? It
  // says a word made for this once to its parent, and the browser says which
  // window that came from. One that the page made itself (not trusted) says
  // whatever window the page likes
  const awaited = new Map();
  const frameOf = (w, root = document) => {
    for (const e of root.querySelectorAll("*")) {
      if (e.localName === "iframe" && e.contentWindow === w) return e;
      const within = e.shadowRoot && frameOf(w, e.shadowRoot);
      if (within) return within;
    }
    return null;
  };
  if (window === top) addEventListener("message", (e) => { const n = e.isTrusted && e.data?.commonty; if (typeof n === "string" && awaited.has(n)) { const done = awaited.get(n); awaited.delete(n); done(frameOf(e.source)); } }, true);
  const spoke = new Map();
  const listen = (n) => spoke.set(n, new Promise((done) => { awaited.set(n, done); setTimeout(() => { awaited.delete(n); done(null); spoke.delete(n); }, 1000); }));
  /** Whether that frame is in sight; with a token, the menu put under its field */
  const place = async (m) => {
    const e = await spoke.get(m.n);
    if (!e || !clear(e, ours)) return false;
    if (!m.token) return true;
    close();
    const r = e.getBoundingClientRect(), left = r.left + e.clientLeft, top = r.top + e.clientTop, within = (v, most) => Math.min(Math.max(Number(v) || 0, 0), most);
    // inside the frame's own box, whatever it says of itself
    const x = within(m.at?.x, e.clientWidth), y = within(m.at?.y, e.clientHeight), width = within(m.at?.width, e.clientWidth - x), height = within(m.at?.height, e.clientHeight - y);
    show(e, m.token, undefined, { left: left + x, top: top + y, bottom: top + y + height, width });
    return true;
  };

  const offer = async (field, as) => {
    if (framed && !as && !(own && form(field))) return offerCard(field);
    if (!own || (!as && open?.field === field)) return;
    const other = as || form(field) ? null : details(field);
    if (!as && !other && !form(field)) return;
    close();
    const token = fresh();
    const f = other ? { fresh: [] } : formOf(field, as);
    const m = { code: !f.username && !f.password, fresh: f.fresh.length > 0, up: [...location.ancestorOrigins ?? []], details: other?.kind, asked: Boolean(as), passkey: f.username || f.password ? globalThis.commontyUnder?.() : null };
    if (held) return void await there(field, token, as, m);
    const up = chrome.runtime.sendMessage({ do: "menu", token, ...m }).catch(() => null);
    show(field, token, as); // of no height until its page has something to show
    if (await up !== true && open?.token === token) close();
  };
  // the code that a login just filled here will be asked for: its menu comes
  // up by itself, once, and is filled by a press like any other
  let expected = 0;
  const expect = () => {
    if (!own || expected) return;
    const until = performance.now() + 180_000;
    expected = setInterval(() => {
      if (performance.now() > until) return void (expected = clearInterval(expected) ?? 0);
      if (document.visibilityState !== "visible" || open) return;
      const f = form();
      if (!f?.code.length || f.username || f.password || f.code.some((e) => e.value)) return;
      const r = f.code[0].getBoundingClientRect();
      if (r.top < 0 || r.bottom > innerHeight) return;
      expected = clearInterval(expected) ?? 0;
      offer(f.code[0]);
    }, 500);
  };
  const target = (e) => { const t = within(e.composedPath()[0]); return t?.localName === "input" ? t : null; };
  const fill = (d, values) => {
    const lang = document.documentElement.lang || navigator.language;
    for (const [role, e] of Object.entries(d?.parts ?? {})) {
      const f = { tag: e.localName, type: e.type, hint: `${e.placeholder ?? ""} ${e.labels?.[0]?.textContent ?? ""}`, max: e.maxLength > 0 ? e.maxLength : 0, options: [...e.options ?? []].map((o) => ({ value: o.value, text: o.text })) };
      const v = detail(role, values, f, lang);
      if (v) put(e, v);
    }
    return Boolean(d);
  };

  addEventListener("click", (e) => { if (e.isTrusted && target(e)) offer(target(e)); else if (e.isTrusted) close(); }, true);
  addEventListener("focusin", (e) => { if (e.isTrusted && target(e) && performance.now() - tabbed < 500) offer(target(e)); }, true);
  // typed in a user name's field: the menu shows those that go with it. In any
  // other field it is in the way: gone
  addEventListener("input", (e) => {
    if (!e.isTrusted || !open) return;
    const f = target(e);
    if (f !== open.field || f.type === "password" || formOf(f, open.as)?.username !== f) return close();
    chrome.runtime.sendMessage({ do: "typed", token: open.token, text: f.value.slice(0, 100) }).catch(() => {});
  }, true);
  addEventListener("scroll", close, true);
  addEventListener("resize", close);
  // whatever goes to full screen or leaves it, also what was there before, lies
  // over the page anew: the menu is not put up over it again, it is gone
  addEventListener("fullscreenchange", close, true);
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
    // as it is now: what a person cannot see gets nothing
    if (!e || e.disabled || typeof v !== "string" || !sight(e)) return;
    e.focus(); // some are locked until they have it
    if (e.readOnly) return;
    e.value = v;
    for (const t of ["input", "change"]) e.dispatchEvent(new Event(t, { bubbles: true, composed: true }));
  };

  // the form's own button pressed, for a person who has chosen that: only a
  // form filled whole, with one button that can be meant
  const send = (f) => {
    const own = [f.username, f.password, ...f.code].filter(Boolean), values = own.map((e) => e.value);
    const g = own[0]?.form;
    if (!g || own.some((e) => e.form !== g || !e.value)) return;
    const drawn = (e) => e.getClientRects().length > 0 && e.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    // something more to write or to choose: the person's
    const more = [...g.elements].some((e) => !own.includes(e) && drawn(e) && !e.disabled && (e.localName === "textarea" || (e.localName === "input" && !/^(submit|image|button|reset|checkbox|radio|hidden)$/.test(e.type))) && !e.value);
    if (more) return;
    const words = (b) => (b.value || b.getAttribute("aria-label") || b.textContent || "").trim();
    let tries = 0;
    const press = () => {
      // begun to change it, or gone: left alone
      if (!g.isConnected || own.some((e, i) => e.value !== values[i])) return;
      let all = [...g.elements].filter((b) => (b.localName === "button" || b.localName === "input") && (b.type === "submit" || b.type === "image") && drawn(b));
      if (all.length > 1) all = all.filter((b) => sends(words(b)));
      if (all.length !== 1) return;
      if (all[0].disabled) { if (++tries < 15) setTimeout(press, 100); return; } // until the page has seen the values
      if (g.noValidate || g.checkValidity()) all[0].click();
    };
    setTimeout(press, 50);
  };

  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (from.id !== chrome.runtime.id || from.tab) return;
    if (m.do === "expect") expect();
    else if (m.do === "offer") {
      const field = own && active();
      if (field) offer(field, m.as);
      answer(Boolean(field));
    // what there is to fill, asked before the app is
    } else if (m.do === "wants") {
      const f = own && (m.token ? (open?.token === m.token ? formOf(open.field, open.as) : null) : form(null, m.fresh));
      answer(f ? { touched: navigator.userActivation.hasBeenActive, login: Boolean(f.username || f.password), code: f.code.length > 0, fresh: f.fresh.length > 0 } : null);
    // a card or an address: which parts the form shows, then those alone
    } else if (m.do === "parts") {
      const d = own && open?.token === m.token ? details(open.field) : null;
      answer(d && { kind: d.kind, parts: Object.keys(d.parts) });
    } else if (m.do === "details") {
      const d = own && open?.token === m.token ? details(open.field) : null;
      close();
      answer(fill(d, m.values));
    // a payment company's frames, one part of a card in each perhaps: which
    // parts are here, said by a message of its own, so that the browser says from whom
    } else if (m.do === "who") {
      const d = framed && details(null);
      if (d && Object.keys(d.parts).length) chrome.runtime.sendMessage({ do: "here", n: m.n, parts: Object.keys(d.parts) }).catch(() => {});
    } else if (m.do === "point") {
      if (parentOf) parent.postMessage({ commonty: m.n }, parentOf);
      answer(Boolean(parentOf));
    } else if (m.do === "part") answer(framed ? fill(details(null), m.values) : false);
    else if (m.do === "listen") { listen(m.n); answer(true); }
    else if (m.do === "place") { place(m).then(answer); return true; }
    else if (m.do === "close") {
      if (open?.there && open.token === m.token) open = null;
    } else if (m.do === "fill") {
      // the fields as they are found now: a page may have changed since
      const byHandNow = Boolean(open?.as);
      const f = m.token ? (open?.token === m.token ? formOf(open.field, open.as) : null) : form(null, m.fresh);
      // for one opened to be filled: a person who has begun here goes on alone
      if (m.alone && navigator.userActivation.hasBeenActive) return answer(false);
      close();
      if (f && own) {
        put(f.username, m.values.username);
        // a page may draw the form anew once it has the name, or a part of it:
        // then the fields that are in their places now, the same by all they
        // say of themselves. Once at once, and once a moment later
        const same = (a, b) => (!a && !b) || (a && b && ["type", "name", "id", "autocomplete"].every((k) => a[k] === b[k]));
        const anew = () => {
          if (!f.password || (f.password.isConnected && (!f.username || f.username.isConnected))) return false;
          const now = form(null, false, (g) => same(g.password, f.password) && same(g.username, f.username) && (!f.username?.isConnected || g.username === f.username));
          if (now) [f.username, f.password] = [now.username, now.password];
          return Boolean(now);
        };
        const again = () => { if (anew() && f.username && !f.username.value) { put(f.username, m.values.username); anew(); } };
        again();
        put(f.password, m.values.password);
        setTimeout(() => { again(); if (f.password?.isConnected && !f.password.value) put(f.password, m.values.password); }, 120);
        for (const e of f.fresh) put(e, m.values.fresh);
        const code = m.values.code;
        // in boxes, one to each
        if (code) f.code.forEach((e, i) => put(e, f.code.length > 1 ? code[i] ?? "" : code));
        // not where a person said by hand what the fields are
        if (m.send === true && !f.fresh.length && !byHandNow) send(f);
      }
      answer(Boolean(f && own));
    }
  });
  // the press that woke us, which came before these lines
  const first = globalThis.commonty.pressed;
  if (first?.isConnected && active() === first) offer(first);
  Object.assign(globalThis.commonty, { page: true, own, active, byHand, pressed: null });
}

// The walk from app to app (walk.rs, BetweenApps): Photos with a video
// playing, then Movies with a film playing, then Pages, then Home, over and
// over. What an app leaves behind is counted: its listeners on the window and
// the document, its timers, its videos and what it put in the page; and each
// app must be drawn on every visit as on the first.
window.__between = (() => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const until = async (what, look, most = 10000) => {
    for (const t0 = performance.now(); performance.now() - t0 < most; await sleep(20)) { const v = look(); if (v) return v; }
    throw new Error(`waited in vain for ${what}`);
  };
  const $ = (s) => document.querySelector(s);

  // from here on, what is added and not taken away again
  const heard = [], timers = new Set(), media = [];
  const places = [[window, "window"], [document, "document"], [document.documentElement, "html"], [document.body, "body"]];
  const same = (a, b) => a.on === b.on && a.type === b.type && a.f === b.f && a.capture === b.capture;
  const flag = (o, k) => (typeof o === "object" && o ? Boolean(o[k]) : k === "capture" && Boolean(o));
  const drop = (l) => { const i = heard.findIndex((x) => same(x, l)); if (i >= 0) heard.splice(i, 1); };
  const { addEventListener: add, removeEventListener: remove } = EventTarget.prototype;
  EventTarget.prototype.addEventListener = function (type, f, o) {
    const on = places.find(([t]) => t === (this ?? window))?.[1];
    if (on && f && !o?.signal?.aborted) {
      const l = { on, type, f, capture: flag(o, "capture") };
      if (!heard.some((x) => same(x, l))) {
        heard.push(l);
        o?.signal && add.call(o.signal, "abort", () => drop(l), { once: true });
        flag(o, "once") && add.call(this ?? window, type, () => drop(l), { once: true, capture: l.capture });
      }
    }
    return add.call(this ?? window, type, f, o);
  };
  EventTarget.prototype.removeEventListener = function (type, f, o) {
    const on = places.find(([t]) => t === (this ?? window))?.[1];
    if (on) drop({ on, type, f, capture: flag(o, "capture") });
    return remove.call(this ?? window, type, f, o);
  };
  const every = window.setInterval, stop = window.clearInterval;
  window.setInterval = (...a) => { const t = every.apply(window, a); timers.add(t); return t; };
  window.clearInterval = (t) => { timers.delete(t); return stop.call(window, t); };
  const make = Document.prototype.createElement;
  document.createElement = function (name, ...a) { const e = make.call(document, name, ...a); if (/^(video|audio)$/i.test(name)) media.push(e); return e; };

  // how a screen is drawn: each kind of element (its class and its parent's)
  // by the first of it, but for what the script sets on the element itself
  const LOOK = ["display", "position", "color", "background-color", "font-family", "font-size", "font-weight", "padding-top", "padding-left", "border-top-left-radius", "border-top-width", "gap", "z-index", "overflow-x"];
  const drawn = () => {
    const kind = (e) => `${e.localName}.${[...e.classList].join(".")}`;
    const out = {};
    for (const e of document.querySelectorAll("#header, #header *, #view, #view *")) {
      const k = `${kind(e.parentElement)} > ${kind(e)}`;
      if (k in out) continue;
      const css = getComputedStyle(e);
      out[k] = Object.fromEntries(LOOK.filter((p) => !e.style.getPropertyValue(p)).map((p) => [p, css.getPropertyValue(p)]));
    }
    return out;
  };
  // drawn, once it stands still
  const settled = async () => {
    let last = JSON.stringify(drawn());
    for (let i = 0; i < 20; i++) { await sleep(150); const now = JSON.stringify(drawn()); if (now === last) break; last = now; }
    return JSON.parse(last);
  };

  const first = {}, wrong = new Set();
  const look = async (app) => {
    const now = await settled();
    const was = (first[app] ??= now);
    for (const k of Object.keys(was)) for (const p of Object.keys(now[k] ?? {})) {
      if (p in was[k] && was[k][p] !== now[k][p]) wrong.add(`${app}: ${k} has ${p} ${now[k][p]}, not ${was[k][p]}`);
    }
    return Object.keys(was).length;
  };
  // `app` is left: nothing of it plays, or stays over the next screen. Only
  // the players held ready (video.js, hold) keep a video, paused
  const left = (app) => {
    for (const v of media) {
      if (!v.paused) wrong.add(`${app}: a ${v.localName} plays on`);
      else if (v.getAttribute("src") && !v.closest(".ph-shelf, .mv-held")) wrong.add(`${app}: a ${v.localName} is not let go`);
    }
    if ($(".mv-player")) wrong.add(`${app}: its player is over the next screen`);
  };
  const counts = () => {
    const n = {};
    const count = (k) => { n[k] = (n[k] ?? 0) + 1; };
    for (const l of heard) count(`${l.type} listener on ${l.on}`);
    for (const e of document.body.children) count(`${e.localName}.${e.className} in body`);
    for (const e of document.head.children) count(`${e.localName} in head`);
    n["repeating timer"] = timers.size;
    n["held player"] = media.filter((v) => v.getAttribute("src")).length;
    return n;
  };

  // one round; `spoil` does the harm the proof below looks for
  let rounds = 0;
  const round = async (spoil = {}) => {
    const { go } = await import("./app.js");
    go("photos");
    await until("Photos", () => document.querySelectorAll(".ph-tile :is(canvas, img)").length > 10);
    const kinds = await look("Photos");
    [...document.querySelectorAll(".ph-tile")].find((t) => t.querySelector(".ph-dur")).click();
    await until("a video playing", () => { const v = $(".ph-stage video"); return v && !v.paused && v.currentTime > 0; });
    go("movies");
    left("Photos");
    await until("Movies", () => $(".mv-hero") && document.querySelectorAll(".mv-card").length > 8);
    await look("Movies");
    [...document.querySelectorAll(".mv-card")].find((c) => c.querySelector(".t")?.textContent === "Severance").click();
    (await until("Start over", () => [...document.querySelectorAll(".mv-t-actions button")].find((b) => b.textContent === "Start over"))).click();
    await until("a film playing", () => { const v = $(".mv-player video"); return v && !v.paused && v.currentTime > 0; });
    // drawn again in its place, as when a space is added: the film goes on
    const film = $(".mv-player video");
    go("movies");
    if (film !== $(".mv-player video") || film.paused) wrong.add("Movies: the film stopped as the page was drawn again");
    go("pages");
    left("Movies");
    await until("Pages", () => document.querySelectorAll(".pages-screen .blk").length > 0);
    spoil.pages?.();
    await look("Pages");
    go("home");
    left("Pages");
    await until("Home", () => $(".apps .app"));
    spoil.end?.();
    await sleep(300);
    rounds++;
    return kinds;
  };

  const report = { done: null, wrong: null };
  const run = (work) => { report.done = report.wrong = null; wrong.clear(); work().then((n) => { report.wrong = [...wrong]; report.done = n; }, (e) => { report.wrong = [...wrong, String(e)]; report.done = 0; }); };
  // what may come at any round, and how many there may be: the players held
  // ready (video.js, MOST_HELD, for all apps) and the one shelf of each app
  const MOST = { "held player": 2, "div.ph-shelf in body": 1, "div.mv-held in body": 1 };
  const more = (was, now) => { for (const k of Object.keys(now)) { const most = MOST[k] ?? was[k] ?? 0; if (now[k] > most) wrong.add(`${now[k] - most} more ${k}`); } };
  let base = null;
  return {
    report,
    said: () => `${rounds} rounds, ${media.length} videos made, ${heard.length} listeners and ${timers.size} timers there, ${report.done} kinds of element in Photos; ${report.wrong?.length ? report.wrong.slice(0, 8).join("; ") : "nothing left behind"}`,
    // two rounds: what an app sets up once is set up
    start: () => run(async () => { await round(); const n = await round(); base = counts(); more(base, base); return n; }),
    // two more add nothing
    again: () => run(async () => { await round(); const n = await round(); more(base, counts()); return n; }),
    // and it would be seen if they did: a style lost, a listener and a timer
    // left, a video playing on. Pages loses its style: without Photos' the
    // grid grows under its own ResizeObserver, which the walk takes as an error
    spoilt: () => run(async () => {
      const sheet = $('link[href$="pages/pages.css"]');
      const off = () => {}; let timer, fake;
      try {
        await round({
          pages: () => { sheet.disabled = true; },
          end: () => {
            window.addEventListener("resize", off);
            timer = setInterval(off, 60000);
            fake = document.createElement("video");
            Object.defineProperty(fake, "paused", { value: false });
            left("Spoilt");
          },
        });
        more(base, counts());
        return 1;
      } finally {
        sheet.disabled = false;
        window.removeEventListener("resize", off);
        clearInterval(timer);
        media.splice(media.indexOf(fake), 1);
      }
    }),
  };
})();

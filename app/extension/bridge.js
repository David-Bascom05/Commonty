// Between the page's script (passkeys.js) and the worker. Whose site it is
// the browser tells the worker; what comes from here is only what is asked.
// Before a person's own press nothing is asked for a page, and one request
// for each press: a page that asks by itself would know its visitors by their
// passkeys. Every no takes the same time and says the same, whatever it is for
{
  const NO = 700; // ms until any no
  const PRESSED = 5000; // ms a press counts, for a site that first asks its server
  let pressed = -Infinity, now = null; // the one request being looked at or asked about
  // the one waiting to be offered under a field: it stays here, and the app is
  // not asked, until a person brings up the menu there
  let under = null;
  const answer = (n, v) => dispatchEvent(new CustomEvent("commonty-passkey-answer", { detail: JSON.stringify({ n, answer: v }) }));
  // here before any script of the page, which so cannot keep a press from it, nor make one
  const press = (e) => { if (e.isTrusted && (e.type === "click" || e.key === "Enter")) pressed = performance.now(); };
  for (const t of ["click", "keydown"]) addEventListener(t, press, true);
  // what the page raised over everything, and when: for box.js, in a browser
  // that has no word of its own on what lies over what
  const raised = globalThis.commontyRaised = new WeakSet();
  addEventListener("beforetoggle", (e) => { if (e.newState === "open") raised.add(e.composedPath()[0]); }, true);
  // gone to full screen, for the first time or again: over everything as well
  addEventListener("fullscreenchange", (e) => { const at = e.composedPath()[0]; if (at.matches?.(":fullscreen")) raised.add(at); }, true);
  const stop = (n) => chrome.runtime.sendMessage({ do: "passkey-stop", n }).catch(() => {});

  addEventListener("commonty-passkey", (e) => {
    let m = null;
    try { m = JSON.parse(e.detail); } catch { return; }
    const n = Number(m?.n);
    if (m?.stop === true) {
      if (under?.n === n) under = null;
      if (now?.n !== n) return;
      now = null;
      stop(n);
      return;
    }
    const said = { n, rp: String(m?.rp), challenge: String(m?.challenge), verify: m?.verify === true, allow: Array.isArray(m?.allow) ? m.allow.slice(0, 64).map(String) : [] };
    if (m?.under === true) { under = said; return; }
    const me = { n, up: false };
    const may = !now && performance.now() - pressed < PRESSED;
    setTimeout(() => {
      if (me.up) return;
      if (now === me) { now = null; stop(n); } // too late to be asked about
      answer(n, null);
    }, NO);
    if (!may) return;
    pressed = -Infinity;
    now = me;
    const ask = { do: "passkey", ...said,
      ...(m?.make === true && { make: true, handle: String(m.handle), user: String(m.user), display: String(m.display) }) };
    // an extension just updated is not there any more: a no like any other
    try { chrome.runtime.sendMessage(ask).then((up) => { if (up === true && now === me) me.up = true; }, () => {}); } catch { /* the same */ }
  });
  globalThis.commontyUnder = () => under; // for page.js, beside this in the page
  chrome.runtime.onMessage.addListener((m, from, reply) => {
    if (from.id !== chrome.runtime.id || from.tab) return;
    if (m.do === "passkey-under") return void reply(under);
    if (m.do !== "passkey-answer") return;
    if (under && under.n === m.n) { under = null; return answer(m.n, m.answer); }
    if (now?.n !== m.n || !now.up) return;
    now = null;
    answer(m.n, m.answer);
  });
}

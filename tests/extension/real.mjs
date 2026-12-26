// Sign-in and sign-up pages shaped like the ones people meet, written
// by us: no site's own code. Each has a site of its own, p01.test and on, and
// goes through a login's whole life in fill.mjs ("a real page"): saved,
// offered, filled, sent, its password changed. `got` is what the page itself
// was sent, which is what counts.
//   kind   login (else said), signup, change, code, foreign (nothing there)
//   html   the page, or { path: page } for several
//   u p    the fields (a selector, or "R.x" for one out of a selector's reach)
//   open   pressed first, for a form that is not there yet
//   next   pressed between the name and the password
//   go     what sends it; "Enter" for the key
//   tab    from field to field with Tab: the menu lies over the next one
//   more   other fields a person fills themselves
// A field with data-trap must stay as it was
const css = "body{font:17px Georgia;margin:40px;min-height:760px}input{height:36px;width:300px;font-size:16px}label{display:block;margin:10px 0}button,.btn{height:40px;padding:0 16px}";
const doc = (body, lang = "en") => `<!doctype html><html lang="${lang}"><title>A page</title><style>${css}</style><body>${body}`;
// a page that sends by script: what it holds, and the form gone
const GOT = `<script>const sentNow = (o) => setTimeout(() => { window.got = o; document.querySelector("main").innerHTML = "<h1>Welcome</h1>"; }, 150);</script>`;
// a field as the frameworks keep it: its value in the page's own state, which
// only an input event with a value new to it changes, and which is drawn back
const HELD = `<script>const state = {};
const hold = (e, k, then) => {
  const real = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"); let last = "";
  Object.defineProperty(e, "value", { configurable: true, get() { return real.get.call(this); }, set(v) { last = String(v); real.set.call(this, v); } });
  state[k] = "";
  e.addEventListener("input", () => { const now = real.get.call(e); if (now === last) return; last = now; state[k] = now; then?.(); });
  setInterval(() => { if (real.get.call(e) !== state[k]) e.value = state[k]; }, 60);
};</script>`;
// a form that is drawn from the page's state, all of it, when the name is in.
// The page puts the focus back where a person pressed
const REDRAWN = (how) => `${GOT}<main id="app"></main><script>const s = { username: "" }; let last = "";
addEventListener("mousedown", (e) => { last = e.target.id; }, true);
const draw = () => {
  app.innerHTML = '<form><label>User name <input id="u"></label><label>Password <input id="p" type="password"></label><button id="go">Sign in</button></form>';
  const f = app.firstChild; f[0].value = s.username;
  f[0].onchange = () => { s.username = f[0].value; ${how}; };
  f.onsubmit = (e) => { e.preventDefault(); sentNow({ username: s.username, password: f[1].value }); };
  setTimeout(() => document.getElementById(last)?.focus());
};
draw();</script>`;
const pair = (u, p) => `<label>${u} <input id="u" name="username"></label><label>${p} <input id="p" name="password" type="password"></label>`;
const at = (name, html, o = {}) => ({ name, kind: "login", u: "#u", p: "#p", go: "#go", ...o, html });

export const real = [
  at("name and password, sent by the form", doc(`<form action="/done"><h1>Sign in</h1>${pair("User name", "Password")}<button id="go">Sign in</button></form>`)),
  at("the name first, the password on the next page", {
    "/": doc(`<form action="/two"><h1>Sign in</h1><label>Email <input id="u" name="username" type="email"></label><button id="next">Next</button></form>`),
    "/two": doc(`<form action="/done"><h1>Welcome back</h1><input name="username" type="hidden" id="carry"><label>Password <input id="p" name="password" type="password"></label><button id="go">Sign in</button></form><script>carry.value = new URLSearchParams(location.search).get("username")</script>`),
  }, { next: "#next", email: true }),
  at("the name first, the password drawn in its place", doc(`${GOT}<main><h1>Log in</h1><div id="w"><input id="u" name="identifier" type="email" placeholder="Email address" autocomplete="username"><button id="next">Continue</button></div></main>
    <script>next.onclick = () => { const user = u.value; w.innerHTML = '<p>' + user + '</p><p>Loading</p>'; setTimeout(() => { w.innerHTML = '<p>' + user + '</p><input id="p" name="credential" type="password" placeholder="Password"><button id="go">Log in</button>'; document.querySelector("#go").onclick = () => sentNow({ username: user, password: document.querySelector("#p").value }); }, 500); };</script>`), { next: "#next", email: true }),
  at("both steps in a strip that slides, the second cut off", doc(`${GOT}<style>#cut{width:340px;overflow:hidden}#strip{display:flex;width:680px;transition:transform .2s}#strip>div{width:340px}</style><main><div id="cut"><div id="strip"><div><label>Email <input id="u" type="email" name="email"></label><button type="button" id="next">Next</button></div><div><label>Password <input id="p" type="password" name="password"></label><button type="button" id="go">Sign in</button></div></div></div></main>
    <script>next.onclick = () => { window.early = p.value; strip.style.transform = "translateX(-340px)"; }; go.onclick = () => sentNow({ username: u.value, password: p.value, early: window.early });</script>`), { next: "#next", email: true, unseen: true }),
  at("an app that draws the form late and keeps the values itself", doc(`${GOT}${HELD}<main id="app"><p>Loading</p></main>
    <script>setTimeout(() => { app.innerHTML = '<form><label for="u">Username</label><input id="u" name="username"><label for="p">Password</label><input id="p" name="password" type="password"><button id="go" disabled>Sign in</button></form>'; const f = app.firstChild, on = () => { f.go.disabled = !(state.username && state.password); }; hold(f.u, "username", on); hold(f.p, "password", on); f.onsubmit = (e) => { e.preventDefault(); sentNow({ ...state }); }; }, 1400);</script>`)),
  at("no form: fields in boxes, and a button that is none", doc(`${GOT}<main><div><div><span>Member ID</span><div><input id="u" name="mid"></div></div><div><span>Password</span><div><input id="p" name="pw" type="password"></div></div><div role="button" tabindex="0" class="btn" id="go">Log in</div></div></main><script>go.onclick = () => sentNow({ username: u.value, password: p.value });</script>`)),
  at("a window over the page", doc(`${GOT}<main><button id="open">Sign in</button><dialog id="d"><h2>Sign in</h2><div>${pair("Email", "Password")}<button id="go">Sign in</button></div></dialog></main><script>document.querySelector("#open").onclick = () => d.showModal(); go.onclick = () => { const o = { username: u.value, password: p.value }; d.close(); sentNow(o); };</script>`), { open: "#open", tab: true }),
  at("each field a part of its own, in shadow roots", doc(`${GOT}<main><login-card></login-card></main><script>
    customElements.define("text-box", class extends HTMLElement { connectedCallback() { const r = this.attachShadow({ mode: "open" }); r.innerHTML = '<style>input{height:36px;width:300px}</style><label>' + this.getAttribute("label") + ' <input id="' + this.getAttribute("in") + '" type="' + (this.getAttribute("type") || "text") + '"></label>'; } get value() { return this.shadowRoot.querySelector("input").value; } });
    customElements.define("push-button", class extends HTMLElement { connectedCallback() { this.attachShadow({ mode: "open" }).innerHTML = '<button id="go"><slot></slot></button>'; } });
    customElements.define("login-card", class extends HTMLElement { connectedCallback() { const r = this.attachShadow({ mode: "open" }); r.innerHTML = '<h1>Sign in</h1><text-box label="Username" in="u"></text-box><text-box label="Password" in="p" type="password"></text-box><push-button>Sign in</push-button>'; const [a, b] = r.querySelectorAll("text-box"); r.querySelector("push-button").onclick = () => sentNow({ username: a.value, password: b.value }); } });</script>`)),
  at("a closed shadow root", doc(`${GOT}<main><div id="h"></div></main><script>const r = h.attachShadow({ mode: "closed" }); r.innerHTML = '<style>input{height:36px;width:300px;display:block;margin:12px}</style><form><input name="username" placeholder="User name"><input name="password" type="password" placeholder="Password"><button>Sign in</button></form>'; const f = r.querySelector("form"); window.R = { u: f[0], p: f[1], go: f[2] }; f.onsubmit = (e) => { e.preventDefault(); sentNow({ username: f[0].value, password: f[1].value }); };</script>`), { u: "R.u", p: "R.p", go: "R.go" }),
  at("in a frame of the same site", {
    "/": doc(`<h1>News</h1><iframe id="f" src="/box" width="600" height="420"></iframe>`),
    "/box": doc(`<form action="/done">${pair("User name", "Password")}<button id="go">Sign in</button></form>`),
  }, { frame: "#f" }),
  at("in a frame of another site", {
    "/": doc(`<h1>Shop</h1><iframe id="f" src="https://SELF-accounts.test/box" width="600" height="420"></iframe>`),
    "/box": doc(`<form action="/done">${pair("User name", "Password")}<button id="go">Sign in</button></form>`),
  }, { kind: "foreign", frame: "#f" }),
  at("signing in and joining side by side", doc(`<div style="display:flex;gap:40px"><form action="/done"><h2>Have an account?</h2><label>Email <input id="u" name="username" type="email"></label><label>Password <input id="p" name="password" type="password"></label><button id="go">Sign in</button></form><form action="/join"><h2>New here?</h2><label>Email <input name="email" type="email" data-trap></label><label>Password <input name="pw" type="password" data-trap></label><button>Create account</button></form></div>`), { email: true }),
  at("a small form in the head of a page with a search", doc(`<header><form action="/find"><input type="search" name="q" placeholder="Search" data-trap><button>Go</button></form><form action="/done"><input id="u" name="username" placeholder="Username" style="width:140px"><input id="p" name="password" type="password" placeholder="Password" style="width:140px"><button id="go">Log in</button></form></header><h1>Forum</h1><form><label>Newsletter <input type="email" name="news" data-trap></label><button>Subscribe</button></form>`)),
  at("changing a password: current, new, repeat", doc(`<form action="/done"><h1>Password</h1><label>Current password <input id="o" name="old" type="password"></label><label>New password <input id="p" name="password" type="password"></label><label>Repeat new password <input id="q" name="again" type="password"></label><button id="go">Save</button></form>`), { kind: "change" }),
  at("changing a password in German, in a script's page", doc(`${GOT}${HELD}<main><h1>Passwort ändern</h1><div><input id="o" type="password" placeholder="Bisheriges Passwort"><input id="p" type="password" placeholder="Neues Passwort"><input id="q" type="password" placeholder="Neues Passwort bestätigen"><button id="go">Passwort ändern</button></div></main><script>hold(o, "old"); hold(p, "password"); hold(q, "again"); go.onclick = () => sentNow({ ...state });</script>`, "de"), { kind: "change" }),
  at("setting a password anew from a letter's link", doc(`<form action="/done"><h1>Choose a new password</h1><p>for ana@mail.test</p><label>New password <input id="p" name="password" type="password"></label><label>Confirm <input id="q" name="again" type="password"></label><button id="go">Reset password</button></form>`), { kind: "signup", u: null }),
  at("joining: a name, an address, a password with rules", doc(`${GOT}${HELD}<main><h1>Create your account</h1><form><label>Full name <input id="n" name="name"></label><label>Email <input id="u" name="email" type="email"></label><label>Password <input id="p" name="password" type="password"></label><p id="rule">At least 12 characters</p><button id="go" disabled>Create account</button></form></main><script>const f = document.forms[0]; hold(u, "username"); hold(p, "password", () => { rule.hidden = state.password.length > 11; go.disabled = !rule.hidden; }); f.onsubmit = (e) => { e.preventDefault(); sentNow({ ...state }); };</script>`), { kind: "signup", email: true, more: { "#n": "Ana Moreno" } }),
  at("joining: everything asked for twice", doc(`<form action="/done"><h1>Register</h1><label>User name <input id="n" name="username"></label><label>Email <input id="u" name="email" type="email"></label><label>Confirm email <input id="v" name="email2" type="email"></label><label>Password <input id="p" name="password" type="password"></label><label>Confirm password <input id="q" name="again" type="password"></label><button id="go">Register</button></form>`), { kind: "signup", u: "#n", more: { "#u": "ana@mail.test", "#v": "ana@mail.test" } }),
  at("a code in six boxes that jump on", doc(`${GOT}<main><h1>Check your phone</h1><p>Enter the 6-digit code</p><div id="boxes">${'<input class="c" type="tel" maxlength="1" style="width:40px">'.repeat(6)}</div><button id="go" disabled>Verify</button></main><script>const all = [...document.querySelectorAll(".c")]; all.forEach((e, i) => { e.oninput = () => { if (e.value) all[i + 1]?.focus(); go.disabled = all.some((x) => !x.value); }; e.onfocus = () => { const empty = all.findIndex((x) => !x.value); if (empty >= 0 && empty < i) all[empty].focus(); }; }); go.onclick = () => sentNow({ code: all.map((e) => e.value).join("") });</script>`), { kind: "code", p: ".c >> nth=0" }),
  at("a code whose words are only over the field", doc(`<form action="/done"><h1>Two-step verification</h1><p>Enter the 6-digit code from your authenticator app</p><input id="p" name="code" type="text" inputmode="numeric" pattern="[0-9]*"><button id="go">Continue</button></form>`), { kind: "code" }),
  at("fields nobody sees, there to catch robots", doc(`<form action="/done" style="position:relative"><style>form{z-index:0}.z{height:0;overflow:hidden}.cl{position:absolute;left:0;bottom:-90px;clip-path:inset(50%)}.f{opacity:0;position:absolute;left:0;bottom:-90px}</style><div class="z"><input name="email" type="email" data-trap><input name="pass" type="password" data-trap></div><input class="cl" name="login" data-trap><input class="cl" name="password_confirm" type="password" data-trap>${pair("User name", "Password")}<input class="f" name="url" data-trap><button id="go">Sign in</button></form>`)),
  at("Polish, and nothing in English", doc(`<form action="/done"><h1>Zaloguj się</h1><label>Nazwa użytkownika <input id="u" name="username"></label><label>Hasło <input id="p" name="password" type="password"></label><button id="go">Zaloguj</button></form>`, "pl")),
  at("Arabic, right to left, in two steps", doc(`${GOT}<main dir="rtl"><h1>تسجيل الدخول</h1><div id="w"><label>البريد الإلكتروني <input id="u" type="text" name="f1"></label><button id="next">التالي</button></div></main><script>next.onclick = () => { const user = u.value; w.innerHTML = '<label>كلمة المرور <input id="p" type="password" name="f2"></label><button id="go">تسجيل الدخول</button>'; document.querySelector("#go").onclick = () => sentNow({ username: user, password: document.querySelector("#p").value }); };</script>`, "ar"), { next: "#next", email: true }),
  at("Korean, words only inside the fields", doc(`<form action="/done"><input id="u" name="username" placeholder="아이디"><input id="p" name="password" type="password" placeholder="비밀번호"><button id="go">로그인</button></form>`, "ko")),
  at("signing in, called a new password to keep managers out", doc(`<form action="/done" autocomplete="off"><h1>Sign in</h1><label>User name <input id="u" name="username" autocomplete="off"></label><label>Password <input id="p" name="password" type="password" autocomplete="new-password"></label><button id="go">Sign in</button></form>`)),
  at("names made of numbers, no words but the kind", doc(`<form action="/done"><div><input id="u" name="username" class="a81"></div><div><input id="p" name="password" type="password" class="a82"></div><button id="go"><svg width="16" height="16"></svg></button></form><script>document.querySelector("#u").removeAttribute("autocomplete"); u.id = "u"; document.forms[0].onsubmit = () => { };</script>`)),
  at("locked against typing until chosen", doc(`<form action="/done"><label>User name <input id="u" name="username" readonly onfocus="this.removeAttribute('readonly')"></label><label>Password <input id="p" name="password" type="password" readonly onfocus="this.removeAttribute('readonly')"></label><button id="go">Sign in</button></form>`)),
  at("the password shown by its eye, sent with Enter", doc(`${GOT}<main><form><label>Email <input id="u" name="email" type="email"></label><label>Password <input id="p" name="pwd" type="password"></label><button type="button" id="eye" aria-label="Show password">Show</button><button id="go">Log in</button></form></main><script>eye.onclick = () => { p.type = p.type === "text" ? "password" : "text"; }; document.forms[0].onsubmit = (e) => { e.preventDefault(); sentNow({ username: u.value, password: p.value }); };</script>`), { go: "Enter", eye: "#eye", email: true }),
  at("a company beside the name, and Remember me", doc(`<form action="/done"><label>Company code <input id="t" name="tenant" data-trap></label><label>User name <input id="u" name="username"></label><label>Password <input id="p" name="password" type="password"></label><label><input type="checkbox" name="keep" style="width:auto;height:auto"> Remember me</label><button id="go">Log in</button></form>`)),
  at("the password's field drawn anew as the name is typed", doc(`${GOT}<main id="app"><form><label>User name <input id="u" name="username"></label><div id="w"></div><button id="go">Sign in</button></form></main><script>const f = document.forms[0], draw = () => { w.innerHTML = '<label>Password <input id="p" type="password"></label>'; }; draw(); u.oninput = () => queueMicrotask(draw); f.onsubmit = (e) => { e.preventDefault(); sentNow({ username: u.value, password: p.value }); };</script>`)),
  at("the whole form drawn anew once the name is in", doc(REDRAWN("draw()")), {}),
  at("the whole form drawn anew a moment later, the password forgotten", doc(REDRAWN("setTimeout(draw, 60)")), {}),
];
const no = (i) => `p${String(i + 1).padStart(2, "0")}`;
export const site = (r) => no(real.indexOf(r));
/** The page a host and path stand for: p07.test, its copy p07-evil.test, a frame's p11-accounts.test; library.test/p19 for one with codes */
export const realPage = (host, path) => {
  const [, n] = host.match(/^p(\d\d)[-.]/) ?? path.match(/^\/p(\d\d)$/) ?? [];
  if (path === "/done") return doc("<h1>Welcome</h1>");
  const r = n && real[Number(n) - 1];
  if (!r) return null;
  if (path === "/seed") return real[0].html;
  return (typeof r.html === "string" ? r.html : r.html[/^\/p\d\d$/.test(path) ? "/" : path])?.replaceAll("SELF", no(Number(n) - 1)) ?? null;
};

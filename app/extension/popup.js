// The popup from the browser's bar: drawn by the browser, over no page. The
// logins of the site open; words typed look through all of them
import { draw, drawMore, drawPicture, el, KEYS, note, STATES } from "./list.js";
const { settings, signIn, notOn, offer } = globalThis.chosen;
const list = document.getElementById("list"), find = document.getElementById("find");
const port = chrome.runtime.connect({ name: "popup" });
const $ = (id) => document.getElementById(id), gen = $("gen");
let first = null, asked = "", wait, byKey = false;
const words = () => find.value.trim();
const press = (e, m) => { if (e.isTrusted || byKey) port.postMessage(m); };
const show = (v) => {
  if (v.site === null && v.ok) return list.replaceChildren(note("Open a site to fill a login there"));
  draw(list, v, copy, true);
};
// a part of a login onto the clipboard: a user name is here already; a
// password or code the app copies, and takes away again after a while
let told;
const say = (words) => { clearTimeout(told); $("told").textContent = words; told = setTimeout(() => { $("told").textContent = ""; }, 4000); };
const FRONT = "This desktop lets only the window in front copy. Copy it in Commonty";
const PARTS = { user: "User name", password: "Password", code: "One-time code", field: "Field" };
const onto = (text, what) => navigator.clipboard.writeText(text).then(() => say(`${PARTS[what]} copied`), () => say("It could not be copied"));
function copy(e, m) {
  if (m.do !== "copy") return press(e, m);
  if (!e.isTrusted && !byKey) return;
  if (m.what === "user") onto(m.user, "user"); else port.postMessage({ do: "copy", what: m.what, id: m.id });
}
port.onMessage.addListener((v) => {
  if (v.copy) {
    const words = v.did ? (v.copy === "made" ? "Copied" : v.copy === "added" ? "One-time codes added" : `${PARTS[v.copy]} copied`) : v.front ? FRONT : v.error ?? "It could not be copied";
    return v.copy === "made" ? void ($("said").textContent = words) : say(words);
  }
  if (v.more) return drawMore(list, v.more, v.is, press);
  if (v.picture) return drawPicture(list, v.picture, v.is, press);
  if (v.filled || v.put) return window.close();
  if (v.put === false) return void ($("said").textContent = "There is no field for a new password on this page");
  if (v.add) return added(v);
  if (v.made !== undefined) return made(v);
  if (v.filled === false) return list.replaceChildren(note("There is no login form on this page"));
  // an answer to words that have changed since
  if (v.found !== undefined && v.found !== words()) return;
  if (v.found === undefined) {
    first = v;
    if (!v.ok) { find.value = asked = ""; making(false); setting(false); adding(false); }
    $("login").hidden = !v.host;
    $("foot").hidden = !v.ok;
    // nothing to look through until the app is open
    if (find.hidden && v.ok) { find.hidden = false; find.focus(); } else find.hidden = !v.ok;
  }
  show(v);
});
find.addEventListener("input", () => {
  clearTimeout(wait);
  // one letter says too little, one sign of Chinese or Japanese enough
  const w = words();
  if (w.length > 1 || /[^\x00-\u024f]/.test(w)) wait = setTimeout(() => { if (asked !== words()) port.postMessage({ do: "find", text: asked = words() }); }, 120);
  else { asked = ""; if (first) show(first); }
});
// the letter pressed, or its place on a keyboard of another alphabet
const letter = (e) => (/^[a-z]$/i.test(e.key) ? e.key : e.key > "\x7f" ? e.code.replace(/^Key/, "") : "").toUpperCase();
// one key copies a part of the login that has the focus, as its button does
function copyKey(e) {
  const login = document.activeElement?.closest(".login"), what = Object.keys(KEYS).find((k) => KEYS[k] === letter(e));
  if (!login || !what || e.ctrlKey || e.metaKey || e.altKey || e.repeat || e.isComposing) return;
  e.preventDefault();
  const button = login.querySelector(`.parts button[value=${what}]`);
  if (button) { byKey = true; button.click(); byKey = false; }
  else say(login.dataset.asks === "true" ? "This login asks for your PIN. Copy it in Commonty" : `No ${PARTS[what].toLowerCase()} to copy here`);
}
addEventListener("keydown", (e) => {
  if (!e.isTrusted || !gen.hidden || !$("set").hidden || !$("add").hidden) return;
  const rows = [...list.querySelectorAll(".row, .go")], i = rows.indexOf(document.activeElement);
  if (e.key === "Enter" && e.target === find && !e.isComposing) {
    // the words as they are now, not an answer to those before
    if (words() === asked) { byKey = true; rows[0]?.click(); byKey = false; }
  } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && rows.length) {
    e.preventDefault();
    const to = i + (e.key === "ArrowDown" ? 1 : -1);
    if (to < 0 && !find.hidden) find.focus(); else rows[Math.min(Math.max(to, 0), rows.length - 1)].focus();
  } else copyKey(e);
});
$("open").onclick = (e) => { if (e.isTrusted) port.postMessage({ do: "open" }); };

// ---- a new password: made by the app, shown here, kept in the app once it is taken ----
let turn = 0, soon;
const make = () => { const n = Number($("length").value), easy = $("words").checked;
  port.postMessage({ do: "make", n: ++turn, length: easy ? 20 : n, digits: $("digits").checked, symbols: $("symbols").checked, words: easy ? n : null }); };
// of characters or of words, each with its own length
let longs = { false: 20, true: 5 };
$("words").onchange = () => {
  const easy = $("words").checked, l = $("length");
  longs[!easy] = l.value;
  [l.min, l.max] = easy ? [3, 8] : [8, 64];
  $("long").textContent = l.value = longs[easy];
  $("of").textContent = easy ? "Words" : "Length";
  $("mixed").textContent = easy ? "Capital and digit" : "Digits";
  $("others").hidden = easy;
  $("said").textContent = "";
  make();
};
function making(on) {
  if (on) { setting(false); adding(false); }
  gen.hidden = !on;
  list.hidden = on;
  find.hidden = on || !first?.ok;
  $("new").textContent = on ? "Back to logins" : "New password";
  $("pw").textContent = $("said").textContent = "";
  if (on) { make(); $("another").focus(); } else if (!find.hidden) find.focus();
}
function made(v) {
  if (gen.hidden || v.made !== turn) return; // closed, or asked for another since
  if (!v.ok) { making(false); $("foot").hidden = find.hidden = true; return draw(list, v, press); }
  $("pw").textContent = v.ok.password;
  // an app from before makes none
  $("easy").hidden = v.ok.words !== true;
  $("put").hidden = !v.field;
}
$("new").onclick = () => making(gen.hidden);
$("length").oninput = () => { $("long").textContent = $("length").value; clearTimeout(soon); soon = setTimeout(make, 80); };
for (const id of ["digits", "symbols", "another"]) $(id).addEventListener(id === "another" ? "click" : "change", () => { $("said").textContent = ""; make(); });
$("copy").onclick = (e) => {
  const password = $("pw").textContent;
  if (e.isTrusted && password) port.postMessage({ do: "copied", password });
};
// ---- a new login for the site open now, typed here ----
function adding(on) {
  if ($("add").hidden === !on) return;
  if (on) { making(false); setting(false); }
  $("add").hidden = !on;
  list.hidden = on;
  find.hidden = on || !first?.ok;
  $("login").textContent = on ? "Back to logins" : "New login";
  $("user").value = $("secret").value = $("why").textContent = "";
  hide(true);
  if (!on) return;
  $("site").textContent = first.host;
  $("name").value = first.host.replace(/^www\./, "");
  $("where").hidden = true;
  $("folder").replaceChildren();
  port.postMessage({ do: "folders" });
  $("user").focus();
}
const hide = (yes) => { $("secret").type = yes ? "password" : "text"; $("show").textContent = yes ? "Show" : "Hide"; };
function added(v) {
  if ($("add").hidden) return;
  if (v.add === "strong" && v.ok) { $("secret").value = v.ok.password; $("why").textContent = ""; hide(false); return; }
  if (v.add === "folders") {
    const picks = [{ id: "", name: "None" }, ...v.folders].map((f) => Object.assign(document.createElement("option"), { value: f.id, textContent: f.name }));
    $("folder").replaceChildren(...picks);
    $("where").hidden = !v.folders.length;
    return;
  }
  $("save").disabled = false;
  if (v.did) { adding(false); return say("Login saved"); }
  $("why").textContent = STATES[v.why]?.[0] ?? v.error ?? "It could not be saved";
}
$("login").onclick = () => adding($("add").hidden);
$("show").onclick = () => hide($("secret").type === "text");
$("strong").onclick = (e) => { if (e.isTrusted) port.postMessage({ do: "strong" }); };
const save = (e) => {
  if (!e.isTrusted || $("save").disabled) return;
  if (!$("secret").value) { $("why").textContent = "Type a password, or press Make one"; return $("secret").focus(); }
  $("save").disabled = true;
  port.postMessage({ do: "add", name: $("name").value, user: $("user").value, password: $("secret").value, folder: $("folder").value });
};
$("save").onclick = save;
$("add").addEventListener("input", () => { $("why").textContent = ""; });
$("add").addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target.localName === "input" && !e.isComposing) save(e); });
// ---- settings ----
function setting(on) {
  if (on) { making(false); adding(false); }
  $("set").hidden = !on;
  list.hidden = on;
  find.hidden = on || !first?.ok;
  $("settings").textContent = on ? "Back to logins" : "Settings";
  if (on) { chosen(); $("signin").focus(); }
}
// the site open now, and the others to be left alone, each to be taken back
async function chosen() {
  const s = await settings(), here = first?.host;
  $("signin").checked = s.signIn;
  $("offer").hidden = !here;
  $("offer").querySelector("span").textContent = `Offer anything on ${here}`;
  $("here").checked = !s.notOn.includes(here);
  for (const k of $("kinds").querySelectorAll("input")) k.checked = !s.notKinds.includes(k.value);
  const others = s.notOn.filter((x) => x !== here);
  $("sites").hidden = !others.length;
  $("sites").replaceChildren(el("h2", { textContent: "Nothing offered on" }), ...others.map((x) =>
    el("div", {}, el("span", { textContent: x }), el("button", { className: "quiet", textContent: "Offer again", onclick: async (e) => { if (e.isTrusted) { await notOn(x, false); chosen(); } } }))));
}
$("here").onchange = (e) => { if (e.isTrusted && first?.host) notOn(first.host, !e.target.checked); };
// one after the other: each reads what the one before has kept
let kept = Promise.resolve();
$("kinds").onchange = (e) => { const { value, checked } = e.target; if (e.isTrusted) kept = kept.then(() => offer(value, checked)); };
$("settings").onclick = () => setting($("set").hidden);
$("signin").onchange = (e) => { if (e.isTrusted) signIn(e.target.checked); };
$("put").onclick = (e) => { if (e.isTrusted && $("pw").textContent) port.postMessage({ do: "put", password: $("pw").textContent }); };

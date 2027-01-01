// Getting in: signing in, joining with an invite, approval from a device
// already in, the recovery key shown once, and the lock screen
"use strict";

import { el, icon } from "../../kit/dom.js";
import { drawQr } from "../../kit/qr.js";
import { invoke, $, take, status, go, refresh, toast } from "../../app.js";

// the logo, a card, and what goes below it
function gate(card, below = [], wide = false) {
  return el("div", { className: "gate" },
    el("div", { className: `gate-col${wide ? " wide" : ""}` }, el("c-logo"), card, ...below));
}

function card(...children) {
  return el("div", { className: "card-in" }, ...children);
}

// while a press waits for its answer, the button says so
async function trying(control, fn) {
  if (!control) return fn();
  const key = control.tagName === "C-BUTTON" ? "label" : "textContent";
  const was = control[key];
  control[key] = "Trying…";
  control.disabled = true;
  try { return await fn(); }
  finally { control[key] = was; control.disabled = false; }
}

// a form whose submit runs `fn` with the button busy and errors shown in it
function form(fn, ...children) {
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const f = el("form", { noValidate: true }, ...children, problem);
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    const buttons = [...f.querySelectorAll("c-button")];
    for (const b of buttons) b.disabled = true;
    try { await trying(f.querySelector("c-button[type=submit]"), fn); }
    catch (err) { problem.failure = err; problem.hidden = false; }
    finally { for (const b of buttons) b.disabled = false; }
  });
  f.problem = (what) => { problem[typeof what === "string" ? "text" : "failure"] = what; problem.hidden = false; };
  return f;
}

function back(label, to) {
  return el("button", { type: "button", className: "link", text: label, onclick: () => go(to) });
}

const needsPin = () => Boolean(status?.needsPin);
const offers = (way) => Boolean(status?.signIn.includes(way));
const steps = () => 4;

// the device's own PIN, where its key store wants one (TPM)
function pinField(id = "signin-pin") {
  return needsPin() ? el("c-pin", { id, label: "Device PIN" }) : null;
}

async function signedIn(s) {
  if (s.fingerprint) toast("This device is signed in. It opens with its own lock from now on.", "signin");
  if (s.pending) toast(s.pending, "signin");
  await refresh();
}

// signing in another way on a device already set up (a forgotten PIN, a
// cleared TPM): the same account, a new PIN for this device
const againName = (p) => (p?.again ? status?.username ?? "" : "");
function named(id, p) {
  const f = el("c-field", { id, label: "Username", autocomplete: "username", autofocus: !p?.again, readonly: Boolean(p?.again) });
  if (p?.again) f.value = againName(p);
  return f;
}
function againPin(p, id = "signin-pin") {
  return p?.again && needsPin() ? el("c-pin", { id, label: "New device PIN" }) : pinField(id);
}
// files saved here and not yet in the person's storage, and what the apps keep
// there, open with the old key alone: said before they sign in another way, and
// nothing when there are none
function leftBehind() {
  const { filesAlone: files, appsAlone: apps, keyGone } = status ?? {};
  if (!files && !apps && files !== null) return null;
  const n = (files ?? 0) + (apps ?? 0);
  const some = [
    files ? `${files.toLocaleString()} ${files === 1 ? "file" : "files"} on this device` : null,
    apps ? `${apps.toLocaleString()} ${apps === 1 ? "change" : "changes"} in apps such as Passwords and Pages` : null,
  ].filter(Boolean).join(" and ");
  const what = files === null ? "Some files or changes in apps on this device may not be in your storage yet."
    : `${some} ${n === 1 ? "is" : "are"} not in your storage yet.`;
  const lost = n === 1 ? "it is lost" : "they are lost";
  return el("c-notice", { id: "left-behind", tone: "warn",
    text: keyGone ? `${what} Without this device's key ${lost}.`
      : `${what} If you sign in another way ${lost}. Unlock with your PIN to keep ${n === 1 ? "it" : "them"}.` });
}
// where getting in starts: a phone with a camera starts at scanning
const startScreen = () => (status?.canScan ? "welcome" : "login");
function backTo(p) {
  return p?.again ? back("Back", "locked") : back("Back to sign in", startScreen());
}

// a new device asks to be let in: with another device's code, or (none) by
// showing its own; no username either way
export async function addThis(code, pin, again) {
  await invoke("sign_in", { way: { way: "add", code, pin: pin || null } });
  await refresh();
  go("approve", { again });
}

// the camera, straight away; closing it without a code is not an error
async function scanIn(button, problem, pin, again) {
  problem.hidden = true;
  try {
    const code = await invoke("scan_code");
    await trying(button, () => addThis(code, pin, again));
  } catch (e) {
    if (String(e).includes("nothing was scanned")) return;
    problem.failure = e;
    problem.hidden = false;
  }
}

// a phone without a screen lock: its secure hardware makes no key, so this
// comes before any way in, and goes on by itself once there is one
let watching = 0;
export const screenLock = {
  frame: "gate",
  render() {
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const open = el("c-button", { label: "Set a screen lock", full: true, onclick: async () => {
      problem.hidden = true;
      try { await invoke("sign_in", { way: { way: "screenLock" } }); }
      catch (e) { problem.failure = e; problem.hidden = false; }
    } });
    clearInterval(watching);
    watching = setInterval(async () => {
      try {
        const s = await refresh();
        if (s.needsLock) return;
        clearInterval(watching);
        go(s.setUp ? "locked" : s.joining ? "approve" : s.holding ? "pickName" : startScreen(), s.holding ? { name: s.holding.name } : {});
      } catch { /* asked again in a second */ }
    }, 1000);
    return gate(card(
      el("h1", { text: "Set a screen lock on this phone first" }),
      el("p", { className: "lead", text: "Commonty keeps this phone's key behind its screen lock. Set a PIN, pattern or password, then come back here." }),
      open, problem));
  },
  leave() { clearInterval(watching); },
};

// a phone's first screen: scanning the computer's code is the way in
export const welcome = {
  frame: "gate",
  render() {
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const c = card(
      el("h1", { text: "Welcome to Commonty" }),
      el("p", { className: "lead", text: "Signed in on a computer? Open Settings, Account, Add a device there, then scan its code." }),
      pinField(),
      el("c-button", { label: "Scan a code from your computer", icon: "camera", full: true, onclick: (e) => scanIn(e.currentTarget, problem, needsPin() ? take("signin-pin") : null, false) }),
      el("c-button", { label: "I have a username and password", variant: "secondary", full: true, onclick: () => go("login") }),
      el("c-button", { label: "Join with an invite", variant: "secondary", full: true, onclick: () => go("join") }),
      problem);
    return gate(c, [el("div", { className: "out" },
      el("button", { type: "button", className: "link", text: "Type the code instead", onclick: () => go("typeCode") }),
      el("button", { type: "button", className: "link", text: "Passkey, security key or recovery key", onclick: () => go("login") }))]);
  },
};

export const typeCode = {
  frame: "gate",
  render(p = {}) {
    const code = el("c-field", { id: "device-code", label: "Code", placeholder: "XXXX-XXXX-XXXX-XXXX", mono: true, autofocus: true });
    const f = form(async () => {
      const typed = $("device-code").value.trim();
      if (!typed) throw new Error("Type the code shown on your other device.");
      await addThis(typed, needsPin() ? take("signin-pin") : null, p.again);
    },
    el("h1", { text: "Type the code" }),
    el("p", { className: "lead", text: "On a device that's signed in, open Settings, Account, Add a device. The code is under the square." }),
    code,
    againPin(p),
    el("c-button", { label: "Continue", type: "submit", full: true }));
    return gate(card(f), [el("div", { className: "out" }, backTo(p))]);
  },
};

export const login = {
  frame: "gate",
  render(p = {}) {
    const name = named("name", p);
    let f = null;
    const typed = () => {
      const n = $("name").value.trim();
      if (!n) { f.problem("Type your username first."); $("name").focus(); }
      return n;
    };
    // a way that runs in the app (a passkey)
    const passkey = async (e) => {
      const n = typed();
      if (!n) return;
      try {
        await trying(e.currentTarget, async () => signedIn(await invoke("sign_in", { way: { way: "nativePasskey", name: n, pin: status.needsPin ? take("signin-pin") : null } })));
      } catch (e) { f.problem(e); }
    };
    // on another device: no username
    const fromAnother = async (e) => {
      try { await trying(e.currentTarget, () => addThis(null, needsPin() ? take("signin-pin") : null, p.again)); }
      catch (e) { f.problem(e); }
    };
    f = form(async () => {
      const n = typed();
      if (!n) return;
      const call = invoke("sign_in", { way: { way: "password", name: n, password: take("password"), pin: status.needsPin ? take("signin-pin") : null } });
      await signedIn(await call);
    },
    el("h1", { text: p.again ? "Sign in another way" : "Sign in" }),
    p.again && status?.keyGone ? el("c-notice", { tone: "warn", text: "This device's key is gone. Sign in to set it up again." }) : null,
    p.again ? leftBehind() : null,
    name,
    el("c-field", { id: "password", label: "Password", type: "password", autocomplete: "current-password", autofocus: Boolean(p.again) }),
    againPin(p),
    el("c-button", { label: "Sign in", type: "submit", full: true }),
    offers("nativePasskey") ? el("div", { className: "or", text: "or" }) : null,
    offers("nativePasskey") ? el("c-button", { label: "Sign in with a passkey", variant: "secondary", icon: "passkey", full: true, onclick: passkey }) : null);
    const to = (label, screen) => el("button", { type: "button", className: "link", text: label, onclick: () => go(screen, { again: p.again }) });
    const out = el("div", { className: "out" },
      el("button", { type: "button", className: "link", text: "Show a code for a signed-in device", onclick: fromAnother }),
      to("Type a code from a signed-in device", "typeCode"),
      offers("securityKey") ? to("Use a security key", "securityKey") : null,
      to("Use your recovery key", "recovery"),
      p.again ? back("Back", "locked") : el("span", { className: "new" }, "New here? ", back("Join with an invite", "join")),
      !p.again && status?.canScan ? back("Back to scanning", "welcome") : null);
    return gate(card(f), [out]);
  },
};

// what a device that was let in still waits for, at the boxes
const WAITS = {
  unheard: "Your boxes haven't heard of this device yet. This can take a minute.",
  away: "None of your boxes can be reached right now. Trying again.",
  offline: "This device is offline.",
  clock: "This device's clock is wrong, so your boxes turn it away. Set the date and time.",
};

// a new device waits for one already in to let it in
let polling = 0;
export const approve = {
  frame: "gate",
  render(p = {}) {
    const j = status.joining ?? {};
    const shows = Boolean(j.code);
    const qr = el("canvas", { role: "img", ariaLabel: "QR code of the code below" });
    if (shows) drawQr(qr, j.qr);
    const title = el("h1");
    const lead = el("p", { className: "lead" });
    const number = el("div", { className: "check-number", hidden: true });
    const mine = el("div", { className: "mine" }, qr, el("div", { className: "words" }, el("span", { text: "or type this code" }), el("code", { text: j.code ?? "" })));
    const waiting = el("c-notice", { tone: "wait", text: "Waiting for the other device" });
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const again = el("c-button", { label: "Start again", full: true, hidden: true, onclick: () => go(startScreen()) });
    // an older app cannot tell this device whose account it is: typed here
    const older = el("button", { type: "button", className: "link", text: "The other device says no device is waiting?" });
    const olderForm = form(async () => {
      const name = $("older-name").value.trim();
      if (!name) throw new Error("Type your username first.");
      await invoke("sign_in", { way: { way: "stop" } });
      await invoke("sign_in", { way: { way: "join", name, pin: needsPin() ? take("older-pin") : null } });
      await refresh();
      go("approve", { again: p.again, named: true });
    },
    el("p", { className: "hint", text: "It has an older Commonty. Update it, or type your username here and then the new code." }),
    el("c-field", { id: "older-name", label: "Username", autocomplete: "username" }),
    pinField("older-pin"),
    el("c-button", { label: "Show a code for it", type: "submit", variant: "secondary", full: true }));
    const olderBox = el("div", { className: "older", hidden: true }, olderForm);
    older.addEventListener("click", () => { olderBox.hidden = false; older.hidden = true; $("older-name").focus(); });
    older.hidden = !shows || Boolean(p.named);
    // asked before the app was last closed: its key is opened once more
    const on = form(async () => {
      if (await poll(needsPin() ? take("kept-pin") : null)) watch();
    },
    pinField("kept-pin"),
    el("c-button", { label: "Continue", type: "submit", full: true }));

    const show = () => {
      const now = status.joining ?? j;
      const check = now.check;
      on.hidden = !now.kept;
      waiting.hidden = Boolean(now.kept);
      if (now.kept || now.approved) {
        title.textContent = "Almost there";
        lead.textContent = now.kept ? `Joining ${now.name}. Continue where you left off.` : `Your other device let this one in. Joining ${now.name}.`;
        waiting.update({ tone: now.waits === "clock" ? "warn" : "wait", text: WAITS[now.waits] ?? "Waiting for your boxes" });
        for (const e of [number, mine, older, olderBox]) e.hidden = true;
        return;
      }
      title.textContent = check ? "Check the number" : shows ? "Add this device" : "Almost there";
      lead.textContent = check
        ? `Joining ${now.name}. Your other device must show this same number. Press Approve there only if it does.`
        : shows
          ? "On a device that's signed in, open Settings, Account, Add a device. Type this code there, or scan it with your phone."
          : `Joining ${now.name}. Waiting for your other device to show the number.`;
      number.textContent = check ?? "";
      number.hidden = !check;
      mine.hidden = !shows || Boolean(check);
      if (check) { older.hidden = true; olderBox.hidden = true; }
    };
    show();

    let busy = false;
    // true while it goes on
    const poll = async (pin = null) => {
      if (busy) return false;
      busy = true;
      try {
        const s = await invoke("sign_in", { way: { way: "poll", pin } });
        problem.hidden = true;
        if (s.done) { clearInterval(polling); await signedIn(s); return false; }
        if (s.joining) { status.joining = s.joining; show(); }
        return true;
      } catch (e) {
        problem.failure = e;
        problem.hidden = false;
        // refused or run out: nothing more to wait for
        const left = (await invoke("status")).joining;
        if (left) {
          status.joining = left;
          show();
          return !left.kept;
        }
        clearInterval(polling);
        waiting.hidden = true;
        title.textContent = "Not added";
        lead.hidden = true;
        on.hidden = true;
        number.hidden = true;
        mine.hidden = true;
        older.hidden = true;
        again.hidden = false;
        return false;
      } finally { busy = false; }
    };
    clearInterval(polling);
    // the key was opened when this device asked: nothing more to type
    const watch = () => { polling = setInterval(() => { if (status?.joining) poll(); }, 2000); };
    if (!j.kept) watch();
    const stop = el("button", { type: "button", className: "link", text: "Cancel", onclick: async () => {
      clearInterval(polling);
      try { await invoke("sign_in", { way: { way: "stop" } }); await refresh(); } catch (e) { toast(e, "error"); }
      go(p.again ? "locked" : startScreen());
    } });
    const c = card(title, lead, number, mine, waiting, problem, on, again, older, olderBox);
    c.classList.add("approve-card");
    return gate(c, [el("div", { className: "out" }, stop)]);
  },
  leave() { clearInterval(polling); },
};

function titled(name, tone, text) {
  return el("div", { className: "titled" }, el("span", { className: `tile ${tone}` }, icon(name)), el("h1", { text }));
}

export const securityKey = {
  frame: "gate",
  render(p = {}) {
    const f = form(async () => {
      const call = invoke("sign_in", { way: { way: "securityKey", name: $("key-name").value.trim(), keyPin: take("key-pin") || null, pin: status.needsPin ? take("signin-pin") : null } });
      await signedIn(await call);
    },
    titled("key", "amber", "Security key"),
    named("key-name", p),
    el("c-field", { id: "key-pin", label: "Key PIN", type: "password" }),
    againPin(p),
    el("c-button", { label: "Continue", type: "submit", full: true }),
    el("p", { className: "hint", text: "Plug in your key. Touch it when it blinks." }));
    return gate(card(f), [el("div", { className: "out" }, backTo(p))]);
  },
};

export const recovery = {
  frame: "gate",
  render(p = {}) {
    const f = form(async () => {
      const call = invoke("sign_in", { way: { way: "recovery", name: $("recovery-name").value.trim(), key: take("recovery"), pin: status.needsPin ? take("signin-pin") : null } });
      await signedIn(await call);
    },
    titled("recovery", "", "Recovery key"),
    named("recovery-name", p),
    el("c-field", { id: "recovery", label: "Recovery key", placeholder: "CRK1-XXXXX-XXXXX-…", mono: true, autofocus: Boolean(p.again) }),
    againPin(p),
    el("c-button", { label: "Continue", type: "submit", full: true }));
    return gate(card(f), [el("div", { className: "out" }, backTo(p))]);
  },
};

// a guest's invite is a link, a member's a code: either goes here
const isGuestLink = (t) => t.includes("/guest#");

export const join = {
  frame: "gate",
  render(p) {
    const invite = el("c-field", { id: "invite", label: "Invite code or link", placeholder: "From your invite", mono: true, autofocus: true });
    invite.value = p.invite ?? "";
    const f = form(async () => {
      const code = invite.value.trim();
      if (!code) throw new Error("Type the code from your invite.");
      go("pickName", { invite: code, guest: isGuestLink(code) });
    },
    el("c-steps", { step: 1, of: steps() }),
    el("h1", { text: "Join Commonty" }),
    invite,
    el("c-button", { label: "Continue", type: "submit", full: true }));
    return gate(card(f), [el("span", { className: "out" }, el("span", {}, "Have an account? ", back("Sign in", startScreen())))]);
  },
};

// the username is held for the invite, then this device and the recovery
// key; a guest's, then a display name and this device alone
export const pickName = {
  frame: "gate",
  render(p) {
    const guest = Boolean(p.guest ?? status.holding?.guest);
    const name = el("c-field", { id: "new-name", label: "Username", autocomplete: "username", autofocus: true });
    name.value = p.name ?? status.holding?.name ?? "";
    const held = el("c-notice", { tone: "ok", hidden: true });
    const address = el("span", { className: "address" });
    const shown = () => {
      const n = name.value.trim().toLowerCase();
      address.textContent = `${n || "you"}@${status.mailDomain}`;
      const h = status.holding;
      held.hidden = !(h && h.name === n);
      if (h) held.text = `${h.name} is held for you for ${Math.max(0, Math.round((h.until - Date.now() / 1000) / 60))} minutes`;
    };
    name.addEventListener("input", shown);
    const f = form(async () => {
      const n = name.value.trim().toLowerCase();
      if (status.holding?.name !== n) {
        if (!p.invite) throw new Error("Start again from your invite code.");
        await invoke("sign_in", { way: { way: "hold", invite: p.invite, name: n } });
        await refresh();
        shown();
      }
      if (guest) go("guestName", { invite: p.invite });
      else await prepare();
    },
    el("c-steps", { step: 2, of: guest ? 3 : steps() }),
    el("h1", { text: "Choose a username" }),
    name, held,
    el("c-button", { label: "Continue", type: "submit", full: true }),
    guest ? null : el("p", { className: "hint" }, "Your mail address will be ", address));
    shown();
    return gate(card(f), [el("div", { className: "out" }, el("button", { type: "button", className: "link", text: "Back", onclick: () => go("join", { invite: p.invite }) }))]);
  },
};

// a guest's sign-up, last: the name players see, and this device
export const guestName = {
  frame: "gate",
  render(p) {
    const display = el("c-field", { id: "guest-display", label: "Display name", autocomplete: "nickname", autofocus: true });
    const f = form(async () => {
      const d = display.value.trim();
      if (!d) throw new Error("Type the name players see.");
      await invoke("sign_in", { way: { way: "guest", display: d, pin: needsPin() ? take("guest-pin") : null } });
      await refresh();
      go("games");
    },
    el("c-steps", { step: 3, of: 3 }),
    el("h1", { text: "Your name in games" }),
    display,
    needsPin() ? el("c-pin", { id: "guest-pin", label: "Set a device PIN" }) : null,
    el("c-button", { label: "Join", type: "submit", full: true }));
    return gate(card(f), [el("div", { className: "out" }, el("button", { type: "button", className: "link", text: "Back", onclick: () => go("pickName", { invite: p.invite, guest: true }) }))]);
  },
};

// sign-up, then: the recovery key, made and kept by the app until the account
// is made with it, shown with the groups to type back
async function prepare() {
  const s = await invoke("sign_in", { way: { way: "prepare" } });
  go("recoveryShow", { key: s.recovery, check: s.check });
}

// shown until saved: the only secret the window is ever given
export const recoveryShow = {
  frame: "gate",
  render(p) {
    const code = el("c-codebox", { value: p.key ?? "" });
    code.classList.add("print-this");
    return gate(card(
      el("c-steps", { step: 3, of: steps() }),
      el("h1", { text: "Save your recovery key" }),
      code,
      el("div", { className: "two" },
        el("c-button", { label: "Print", variant: "secondary", full: true, onclick: () => print() }),
        el("c-button", { label: "I've saved it", full: true, autofocus: true, onclick: () => { p.key = null; go("recoveryCheck", { check: p.check }); } }))), [], true);
  },
};

// two groups of the saved key typed back, then the account is made
export const recoveryCheck = {
  frame: "gate",
  render(p) {
    const check = p.check ?? [];
    const fields = check.map((g, i) => el("c-field", { id: `group-${g}`, label: `Group ${g}`, mono: true, autofocus: i === 0 }));
    const f = form(async () => {
      const typed = check.map((g) => take(`group-${g}`)).join(" ");
      await invoke("sign_in", { way: { way: "create", check: typed, pin: needsPin() ? take("create-pin") : null } });
      await refresh();
      go("home");
    },
    el("c-steps", { step: 4, of: steps() }),
    el("h1", { text: "Check your recovery key" }),
    el("div", { className: "two" }, ...fields),
    needsPin() ? el("c-pin", { id: "create-pin", label: "Set a device PIN" }) : null,
    el("c-button", { label: "Create account", type: "submit", full: true }));
    return gate(card(f), [el("div", { className: "out" }, back("Show the key again", "pickName"))]);
  },
};

// The lock card: the person, what is locked, the device PIN and Unlock.
// Commonty's own lock screen and Passwords' unlock (over the page) are this
// one card. `unlock(pin)` gets the PIN taken from the field (emptied before
// it is awaited, so nothing in the page keeps it) and throws to show why
// not; `below` are links under the button. `about` says what is asked where
// that is not the PIN of now: `label` names it, null where none is
export function lockCard({ id, state, unlock, below = [], action = "Unlock", icon: mark = "lock", about = null, label = "Device PIN" }) {
  const who = status?.username ?? "";
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const asks = needsPin() && label !== null;
  const f = el("form", { noValidate: true },
    about ? el("p", { text: about }) : null,
    asks ? el("c-pin", { id, label, autofocus: true }) : null,
    el("c-button", { label: action, type: "submit", full: true, autofocus: !asks }),
    problem,
    ...below);
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    const call = unlock(asks ? take(id) : null);
    try {
      await call;
    } catch (err) {
      problem.failure = err;
      problem.hidden = false;
    }
  });
  return el("div", { className: "card-in" },
    el("span", { className: "avatar", text: (who || "?").slice(0, 1).toUpperCase() }),
    el("div", { className: "who" }, el("h1", { text: who }),
      el("span", { className: "state" }, icon(mark), state)),
    f);
}

export const locked = {
  frame: "locked",
  render() {
    // the app closed itself: something did not finish locking (hooks.rs)
    const ended = (status?.endedFor ?? []).map((n) => n[0].toUpperCase() + n.slice(1));
    const forgot = needsPin() || status?.keyGone
      ? el("button", { type: "button", className: "link", text: "Forgot PIN? Sign in another way", onclick: () => go("login", { again: true }) })
      : null;
    return el("div", { className: "locked" }, lockCard({
      id: "pin",
      state: "Locked",
      below: [
        ended.length ? el("c-notice", { tone: "warn", text: `Commonty closed itself because ${ended.join(" and ")} did not finish locking. Your changes are kept.` }) : null,
        forgot,
      ],
      unlock: async (pin) => {
        try {
          await invoke("unlock", { pin });
          await refresh();
        } catch (err) {
          // the key cannot be opened here any more: straight to signing in again
          await refresh();
          if (status?.keyGone) go("login", { again: true });
          throw err;
        }
      },
    }));
  },
};

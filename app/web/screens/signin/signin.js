// Getting in: signing in, joining with an invite, approval from a device
// already in, the recovery key shown once, and the lock screen
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, $, take, status, go, refresh, toast } from "../../app.js";
import { driveNotes, onDriveNotes, answer } from "../../drive.js";

// the logo, a card, and what goes below it
function gate(card, below = [], wide = false) {
  return el("div", { className: "gate" },
    el("div", { className: `gate-col${wide ? " wide" : ""}` }, el("c-logo"), card, ...below));
}

function card(...children) {
  return el("div", { className: "card-in" }, ...children);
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
    try { await fn(); }
    catch (err) { problem.text = String(err); problem.hidden = false; }
    finally { for (const b of buttons) b.disabled = false; }
  });
  f.problem = (text) => { problem.text = text; problem.hidden = false; };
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
  if (s.fingerprint) toast(`Approved. Both screens show ${s.fingerprint}`, "long");
  if (s.pending) toast(s.pending, "long");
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
function backTo(p) {
  return p?.again ? back("Back", "locked") : back("Back to sign in", "login");
}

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
    // a way that runs in the app (a passkey) or on another device (approval)
    const other = (way) => async () => {
      const n = typed();
      if (!n) return;
      try {
        if (way === "join") {
          await invoke("sign_in", { way: { way: "join", name: n, pin: status.needsPin ? take("signin-pin") : null } });
          await refresh();
          go("approve", { again: p.again });
        } else {
          await signedIn(await invoke("sign_in", { way: { way: "nativePasskey", name: n, pin: status.needsPin ? take("signin-pin") : null } }));
        }
      } catch (e) { f.problem(String(e)); }
    };
    f = form(async () => {
      const n = typed();
      if (!n) return;
      const call = invoke("sign_in", { way: { way: "password", name: n, password: take("password"), pin: status.needsPin ? take("signin-pin") : null } });
      await signedIn(await call);
    },
    el("h1", { text: p.again ? "Sign in another way" : "Sign in" }),
    p.again && status?.keyGone ? el("c-notice", { tone: "warn", text: "This device's key is gone. Sign in to set it up again." }) : null,
    name,
    el("c-field", { id: "password", label: "Password", type: "password", autocomplete: "current-password", autofocus: Boolean(p.again) }),
    againPin(p),
    el("c-button", { label: "Sign in", type: "submit", full: true }),
    offers("nativePasskey") ? el("div", { className: "or", text: "or" }) : null,
    offers("nativePasskey") ? el("c-button", { label: "Sign in with a passkey", variant: "secondary", icon: "passkey", full: true, onclick: other("nativePasskey") }) : null);
    const to = (label, screen) => el("button", { type: "button", className: "link", text: label, onclick: () => go(screen, { again: p.again }) });
    const out = el("div", { className: "out" },
      el("button", { type: "button", className: "link", text: "Approve from another device", onclick: other("join") }),
      offers("securityKey") ? to("Use a security key", "securityKey") : null,
      to("Use your recovery key", "recovery"),
      p.again ? back("Back", "locked") : el("span", { className: "new" }, "New here? ", back("Join with an invite", "join")));
    return gate(card(f), [out]);
  },
};

function drawQr(canvas, rows) {
  const scale = window.devicePixelRatio || 1;
  canvas.width = canvas.height = Math.round(220 * scale);
  const n = rows.length + 2;
  const cell = canvas.width / n;
  const g = canvas.getContext("2d");
  g.fillStyle = "#fff";
  g.fillRect(0, 0, canvas.width, canvas.height);
  g.fillStyle = "#16304F";
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) {
      if (row[x] === "1") g.fillRect(Math.floor((x + 1) * cell), Math.floor((y + 1) * cell), Math.ceil(cell), Math.ceil(cell));
    }
  });
}

// a new device waits for one already in to approve it
let polling = 0;
export const approve = {
  frame: "gate",
  render() {
    const j = status.joining;
    const qr = el("canvas", { role: "img", ariaLabel: "QR code to approve this device" });
    if (j) drawQr(qr, j.qr);
    const waiting = el("c-notice", { tone: "wait", text: "Waiting" });
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const poll = async (pin) => {
      problem.hidden = true;
      try {
        const s = await pin;
        if (s.done) await signedIn(s);
      } catch (e) { problem.text = String(e); problem.hidden = false; }
    };
    // with a key store that wants the PIN, it asks when the person presses
    const check = needsPin()
      ? [pinField(), el("c-button", { label: "Check", full: true,
        onclick: () => poll(invoke("sign_in", { way: { way: "poll", pin: status.needsPin ? take("signin-pin") : null } })) })]
      : [];
    clearInterval(polling);
    if (!needsPin()) {
      polling = setInterval(() => {
        if (status?.joining) poll(invoke("sign_in", { way: { way: "poll", pin: null } }));
      }, 3000);
    }
    const c = card(
      el("h1", { text: "Approve from another device" }),
      el("p", { className: "lead", text: "Scan with a device that's signed in." }),
      qr,
      el("div", { className: "words" }, el("span", { text: "or type this code" }), el("code", { text: j?.code ?? "" })),
      waiting, ...check, problem);
    c.classList.add("approve-card");
    return gate(c, [el("div", { className: "out" }, back("Back to sign in", "login"))]);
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
    return gate(card(f), [el("span", { className: "out" }, el("span", {}, "Have an account? ", back("Sign in", "login")))]);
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

export const locked = {
  frame: "locked",
  render() {
    const who = status?.username ?? "";
    const problem = el("c-notice", { tone: "warn", hidden: true });
    // the drive: a file opened while locked opens once unlocked; files still
    // open in programs at the lock leave the disk when closed (files-drive.md, Locked)
    const opening = el("div", { className: "opening", hidden: true });
    const still = el("c-notice", { hidden: true });
    const unlockB = el("c-button", { label: "Unlock", type: "submit", full: true, autofocus: !needsPin() });
    const drawDrive = (n) => {
      opening.hidden = !n?.lockedOpen;
      if (n?.lockedOpen) opening.replaceChildren(icon("file"), el("span", { text: n.lockedOpen }));
      unlockB.label = n?.lockedOpen != null ? "Unlock and open" : "Unlock";
      still.hidden = !n?.openAtLock?.length;
      if (n?.openAtLock?.length) still.text = `Still open: ${n.openAtLock.join(", ")}. Removed when closed.`;
    };
    drawDrive(driveNotes());
    const stop = onDriveNotes((n) => { if (opening.isConnected) drawDrive(n); else stop(); });
    const f = el("form", { noValidate: true },
      opening,
      needsPin() ? el("c-pin", { id: "pin", label: "Device PIN", autofocus: true }) : null,
      unlockB,
      problem,
      needsPin() || status?.keyGone
        ? el("button", { type: "button", className: "link", text: "Forgot PIN? Sign in another way", onclick: () => go("login", { again: true }) })
        : null);
    f.addEventListener("submit", async (e) => {
      e.preventDefault();
      problem.hidden = true;
      // the PIN goes from the field straight into the one call, and the field
      // is emptied before it is awaited: nothing in the page keeps it
      const call = invoke("unlock", { pin: status.needsPin ? take("pin") : null });
      try {
        await call;
        if (driveNotes()?.lockedOpen != null) answer("unlocked");
        await refresh();
      } catch (err) {
        problem.text = String(err);
        problem.hidden = false;
        // the key cannot be opened here any more: straight to signing in again
        await refresh();
        if (status?.keyGone) go("login", { again: true });
      }
    });
    return el("div", { className: "locked" }, el("div", { className: "card-in" },
      el("span", { className: "avatar", text: (who || "?").slice(0, 1).toUpperCase() }),
      el("div", { className: "who" }, el("h1", { text: who }),
        el("span", { className: "state" }, icon("lock"), "Locked")),
      f, still));
  },
};

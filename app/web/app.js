// The home screen. Everything private comes from the app through its narrow
// commands; this page holds no key and talks to nothing else
"use strict";

const invoke = window.__TAURI__.core.invoke;
const $ = (id) => document.getElementById(id);
let status = null;

function show(id, on) { $(id).hidden = !on; }

// a secret field (a PIN, a password, the recovery key) read once, straight
// into the call it is for, and emptied at once: no page variable keeps it
function take(id) { const v = $(id).value; $(id).value = ""; return v; }

function size(n) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i ? n.toFixed(1) : n} ${units[i]}`;
}

async function refresh() {
  status = await invoke("status");
  show("join", !status.setUp);
  show("account", status.setUp && status.unlocked && status.account !== null);
  show("inbox", status.setUp && status.unlocked && status.account !== null);
  show("owner-code-button", status.setUp && status.unlocked && status.account === null);
  for (const el of document.querySelectorAll(".needs-pin")) el.hidden = !status.needsPin;
  renderJoin();
  renderAccount(status.account);
  show("locked", status.setUp && !status.unlocked);
  show("home", status.setUp && status.unlocked);
  show("lock", status.setUp && status.unlocked);
  show("settings", status.setUp);
  show("pin", status.needsPin);
  show("pin-label", status.needsPin);
  $("about").textContent = `Version ${status.version} · device key in ${status.keyStore}`;
  $("background").checked = status.settings.background;
  $("autostart").checked = status.settings.autostart;
  $("idle").value = status.settings.idleMinutes;
  renderWays(status.signIn);
  if (status.unlocked) await listThings();
  if (status.unlocked && status.account) await listMail();
}

function renderWays(ways) {
  const names = {
    securityKey: "Use a security key", nativePasskey: "Use a passkey",
    password: "Use a password", recovery: "Use the recovery key",
  };
  const forms = { securityKey: "key-pin-form", password: "password-form", recovery: "recovery-form" };
  $("ways").replaceChildren(...ways.filter((w) => names[w]).map((w) => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = names[w];
    b.addEventListener("click", () => {
      for (const f of Object.values(forms)) show(f, f === forms[w]);
      if (!forms[w]) signInAs(w);
    });
    return b;
  }));
  show("add-passkey", ways.includes("nativePasskey"));
}

function renderJoin() {
  const j = status.joining;
  show("joining", j !== null);
  if (j) {
    $("join-code").textContent = j.code;
    drawQr(j.qr);
  }
  show("create-step", status.holding !== null);
  if (status.holding) {
    const mins = Math.max(0, Math.round((status.holding.until - Date.now() / 1000) / 60));
    $("held").textContent = `${status.holding.name} is held for you for ${mins} more minutes.`;
  }
}

function drawQr(rows) {
  const c = $("qr");
  const n = rows.length + 8;
  const cell = Math.floor(c.width / n);
  const g = c.getContext("2d");
  g.fillStyle = "#fff";
  g.fillRect(0, 0, c.width, c.height);
  g.fillStyle = "#000";
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) {
      if (row[x] === "1") g.fillRect((x + 4) * cell, (y + 4) * cell, cell, cell);
    }
  });
}

// what a sign-in step gives back
function stepShown(s) {
  if (s.recovery) {
    $("recovery-key").textContent = s.recovery;
    $("confirm-groups").replaceChildren(...s.confirm.map((i) => {
      const l = document.createElement("label");
      l.textContent = `Group ${i} `;
      const input = document.createElement("input");
      input.className = "group";
      input.autocomplete = "off";
      l.append(input);
      return l;
    }));
    show("recovery-step", true);
  }
  if (s.fingerprint) $("approved").textContent = `Check both screens show ${s.fingerprint}.`;
}

async function signIn(way) {
  $("join-error").textContent = "";
  try { stepShown(await invoke("sign_in", { way })); await refresh(); }
  catch (e) { $("join-error").textContent = String(e); }
}

function signInAs(w) {
  const name = $("name").value.trim();
  if (w === "nativePasskey") {
    signIn({ way: w, name, pin: status.needsPin ? take("signin-pin") : null });
  }
}

async function listThings() {
  const things = await invoke("list_things").catch(() => []);
  show("empty", things.length === 0);
  $("things").replaceChildren(...things.map((t) => {
    const li = document.createElement("li");
    const name = document.createElement("span");
    name.textContent = t.name;
    const s = document.createElement("span");
    s.className = "size";
    s.textContent = size(t.size);
    li.append(name, s);
    li.addEventListener("click", () => openThing(t.name, li));
    return li;
  }));
}

async function openThing(name, li) {
  for (const other of $("things").children) other.classList.toggle("on", other === li);
  $("view-name").textContent = name;
  $("view-text").textContent = "";
  $("view-note").textContent = "";
  try {
    const v = await invoke("open_thing", { name });
    if (v.text !== null) $("view-text").textContent = v.text;
    else $("view-note").textContent = `${size(v.size)}, not text`;
  } catch (e) {
    $("view-note").textContent = String(e);
    await refresh();
  }
}

$("hold").addEventListener("submit", (e) => {
  e.preventDefault();
  signIn({ way: "hold", invite: $("invite").value.trim(), name: $("new-name").value.trim() });
});

$("create").addEventListener("submit", async (e) => {
  e.preventDefault();
  $("join-error").textContent = "";
  const call = invoke("sign_in", { way: { way: "create", pin: status.needsPin ? take("create-pin") : null } });
  try { stepShown(await call); await refresh(); }
  catch (err) { $("join-error").textContent = String(err); }
});

$("confirm").addEventListener("submit", async (e) => {
  e.preventDefault();
  const groups = [...document.querySelectorAll("#confirm-groups .group")].map((i) => i.value.trim());
  $("join-error").textContent = "";
  try {
    await invoke("sign_in", { way: { way: "confirmRecovery", groups } });
    $("recovery-key").textContent = "";
    show("recovery-step", false);
    await refresh();
  } catch (err) { $("join-error").textContent = String(err); }
});

$("signin").addEventListener("submit", (e) => {
  e.preventDefault();
  signIn({ way: "join", name: $("name").value.trim(), pin: status.needsPin ? take("signin-pin") : null });
});

$("password-form").addEventListener("submit", (e) => {
  e.preventDefault();
  signIn({ way: "password", name: $("name").value.trim(), password: take("password"),
    pin: status.needsPin ? take("signin-pin") : null });
});

$("recovery-form").addEventListener("submit", (e) => {
  e.preventDefault();
  signIn({ way: "recovery", name: $("name").value.trim(), key: take("recovery"),
    pin: status.needsPin ? take("signin-pin") : null });
});

$("key-pin-form").addEventListener("submit", (e) => {
  e.preventDefault();
  signIn({ way: "securityKey", name: $("name").value.trim(), keyPin: take("key-pin") || null,
    pin: status.needsPin ? take("signin-pin") : null });
});

// a device waiting for approval asks every few seconds (with a PIN-guarded
// key store, when the person presses the button again with the PIN)
setInterval(async () => {
  if (status?.joining && !status.needsPin) {
    try {
      const s = await invoke("sign_in", { way: { way: "poll", pin: null } });
      if (s.done) { stepShown(s); await refresh(); }
    } catch (e) { $("join-error").textContent = String(e); }
  }
}, 3000);

function renderAccount(a) {
  if (!a) return;
  $("account-name").textContent = a.username;
  show("reminder", a.reminder);
  $("way-list").replaceChildren(...a.ways.map((w) => {
    const li = document.createElement("li");
    const kind = document.createElement("span");
    kind.className = "kind";
    kind.textContent = w.kind;
    const name = document.createElement("span");
    name.textContent = w.thisDevice ? `${w.name} (this device)` : w.name;
    li.append(kind, name);
    if (!w.thisDevice) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = "Revoke";
      b.addEventListener("click", () => manage({ do: "revoke", key: w.key,
        pin: status.needsPin ? take("again") : null }));
      li.append(b);
    }
    return li;
  }));
}

async function manage(action) {
  $("account-error").textContent = "";
  try { stepShown(await invoke("manage", { action })); await refresh(); }
  catch (e) { $("account-error").textContent = String(e); }
}

$("approve").addEventListener("submit", (e) => {
  e.preventDefault();
  manage({ do: "approve", code: $("approve-code").value.trim() });
  $("approve-code").value = "";
});
$("add-key").addEventListener("click", () => manage({ do: "addSecurityKey",
  keyPin: take("manage-key-pin") || null, pin: status.needsPin ? take("again") : null }));
$("add-passkey").addEventListener("click", () => manage({ do: "addPasskey",
  pin: status.needsPin ? take("again") : null }));
$("set-password").addEventListener("click", () => manage({ do: "setPassword",
  password: take("new-password"), pin: status.needsPin ? take("again") : null }));
$("owner-code-button").addEventListener("click", async () => {
  try { $("owner-code").textContent = (await invoke("manage", { action: { do: "ownerCode" } })).ownerCode; }
  catch (e) { $("settings-error").textContent = String(e); }
});

$("unlock").addEventListener("submit", async (e) => {
  e.preventDefault();
  $("unlock-error").textContent = "";
  // the PIN goes from the field straight into the one call, and the field is
  // emptied before it is awaited: nothing in the page keeps it (app/NOTES.md)
  const call = invoke("unlock", { pin: status.needsPin ? $("pin").value : null });
  $("pin").value = "";
  try {
    await call;
    await refresh();
  } catch (err) {
    $("unlock-error").textContent = String(err);
  }
});

$("lock").addEventListener("click", async () => {
  await invoke("lock");
  $("view-name").textContent = "";
  $("view-text").textContent = "";
  $("things").replaceChildren();
  await refresh();
});

async function setSetting(name, value) {
  $("settings-error").textContent = "";
  try { await invoke("set_setting", { name, value }); }
  catch (e) { $("settings-error").textContent = String(e); }
  await refresh();
}
$("background").addEventListener("change", (e) => setSetting("background", e.target.checked));
$("autostart").addEventListener("change", (e) => setSetting("autostart", e.target.checked));
$("idle").addEventListener("change", (e) => setSetting("idleMinutes", Number(e.target.value)));

// what the person does keeps the app unlocked, at most once a minute
let lastActivity = 0;
for (const kind of ["pointerdown", "keydown", "wheel", "touchstart"]) {
  window.addEventListener(kind, () => {
    const now = Date.now();
    if (status?.unlocked && now - lastActivity > 60000) {
      lastActivity = now;
      invoke("activity");
    }
  }, { passive: true });
}

// the app locks by itself when idle or the computer locks: notice it
setInterval(async () => {
  const was = status?.unlocked;
  const now = await invoke("status");
  if (now.unlocked !== was) await refresh();
}, 15000);

refresh();

// ---- mail: one inbox with filters; opened, searched and filtered in the app

let mailOpen = null;

function mailFilter() {
  const v = $("mail-view").value;
  return {
    unread: v === "unread",
    membersOnly: v === "members",
    spam: v === "spam",
    sent: v === "sent",
    to: $("mail-to").value || null,
    label: $("mail-label").value.trim() || null,
    text: $("mail-search").value.trim() || null,
  };
}

function badge(e) {
  const b = document.createElement("span");
  b.className = "badge";
  if (e.member) { b.classList.add("e2e"); b.textContent = "end to end"; }
  else { b.classList.add(e.label); b.textContent = e.label; }
  return b;
}

async function listMail() {
  let list;
  try { list = await invoke("mail", { action: { do: "list", filter: mailFilter() } }); }
  catch (e) { $("mail-error").textContent = String(e); return; }
  const to = $("mail-to");
  const chosen = to.value;
  to.replaceChildren(to.options[0], ...list.addresses.map((a) => {
    const o = document.createElement("option");
    o.value = a; o.textContent = a; return o;
  }));
  to.value = chosen;
  show("mail-empty", list.entries.length === 0);
  $("mail-list").replaceChildren(...list.entries.map((e) => {
    const li = document.createElement("li");
    if (!e.read) li.classList.add("unread");
    const who = document.createElement("span");
    who.className = "who";
    who.textContent = e.sent ? `To ${e.to}` : e.member ? e.from : (e.from || e.fromAddress || "unknown sender");
    if (e.spoofed) who.textContent = e.fromAddress;
    const when = document.createElement("span");
    when.className = "quiet";
    when.textContent = new Date(e.received * 1000).toLocaleString();
    const subject = document.createElement("span");
    subject.className = "subject";
    subject.textContent = (e.subject || "(no subject)") + (e.attachments ? ` · ${e.attachments} attached` : "");
    li.append(who, when, subject, badge(e));
    li.addEventListener("click", () => openMail(e.id, li));
    return li;
  }));
}

async function openMail(id, li) {
  for (const other of $("mail-list").children) other.classList.toggle("on", other === li);
  show("mail-write", false);
  show("mail-aliases", false);
  $("mail-error").textContent = "";
  try {
    const m = await invoke("mail", { action: { do: "open", id } });
    mailOpen = m.entry;
    $("mail-subject").textContent = m.entry.subject || "(no subject)";
    $("mail-from").replaceChildren(
      document.createTextNode(m.entry.sent ? `To ${m.entry.to} ` : m.entry.member ? `${m.entry.from} ` : `${m.entry.from} <${m.entry.fromAddress}> `),
      badge(m.entry));
    // a display name dressed as another address: the real one, first
    $("mail-really").textContent = m.entry.spoofed ? `Really from ${m.entry.fromAddress}` : "";
    show("mail-really", m.entry.spoofed);
    // HTML only in the mail frame, as the app cleaned it; else the text
    $("mail-html").srcdoc = m.html ?? "";
    show("mail-html", m.html !== null);
    $("mail-text").textContent = m.html === null ? m.text : "";
    const notes = [];
    if (m.blocked) notes.push(`${m.blocked} remote ${m.blocked === 1 ? "image" : "images"} not loaded.`);
    if (m.note) notes.push(m.note);
    $("mail-note").textContent = notes.join(" ");
    show("mail-note", notes.length > 0);
    $("mail-links").replaceChildren(...m.links.map((url, index) => {
      const li = document.createElement("li");
      const b = document.createElement("button");
      b.type = "button";
      b.className = "link";
      b.textContent = url;
      b.title = "Open in the browser";
      b.addEventListener("click", () => mailCall({ do: "openLink", id, index }));
      li.append(b);
      return li;
    }));
    show("mail-links", m.links.length > 0);
    $("mail-files").replaceChildren(...m.attachments.map((a) => {
      const li = document.createElement("li");
      const name = document.createElement("span");
      name.textContent = `${a.name} (${a.mime}, ${size(a.size)})`;
      // the real extension on its own: a name cannot hide it
      const ext = document.createElement("span");
      ext.className = "badge";
      ext.textContent = a.ext ? a.ext.toUpperCase() : "no extension";
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = "Save";
      b.addEventListener("click", () => mailCall({ do: "save", id, index: a.index }));
      li.append(ext, name, b);
      return li;
    }));
    show("mail-files", m.attachments.length > 0);
    const reply = $("mail-reply");
    reply.hidden = false;
    reply.disabled = !m.entry.canReply;
    reply.title = m.noReply ?? "";
    show("mail-spam", !m.entry.spam);
    show("mail-not-spam", m.entry.spam);
    show("mail-add-label", true);
  } catch (e) { $("mail-error").textContent = String(e); }
}

// a call that changes nothing in the list
async function mailCall(action) {
  $("mail-error").textContent = "";
  try { return await invoke("mail", { action }); }
  catch (e) { $("mail-error").textContent = String(e); return null; }
}

function renderAttached(list) {
  if (!list) return;
  $("mail-attached").replaceChildren(...list.map((a) => {
    const li = document.createElement("li");
    const name = document.createElement("span");
    name.textContent = `${a.name} (${size(a.size)})`;
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = "Remove";
    b.addEventListener("click", async () => renderAttached(await mailCall({ do: "unattach", index: a.index })));
    li.append(name, b);
    return li;
  }));
}

async function mailDo(action) {
  $("mail-error").textContent = "";
  try { const r = await invoke("mail", { action }); await listMail(); return r; }
  catch (e) { $("mail-error").textContent = String(e); return null; }
}

for (const id of ["mail-view", "mail-to"]) $(id).addEventListener("change", listMail);
for (const id of ["mail-label", "mail-search"]) $(id).addEventListener("change", listMail);
$("mail-spam").addEventListener("click", () => mailOpen && mailDo({ do: "mark", id: mailOpen.id, read: null, spam: true }));
$("mail-not-spam").addEventListener("click", () => mailOpen && mailDo({ do: "mark", id: mailOpen.id, read: null, spam: false }));
$("mail-add-label").addEventListener("change", (e) => {
  if (mailOpen && e.target.value.trim()) mailDo({ do: "label", id: mailOpen.id, label: e.target.value.trim(), on: true });
  e.target.value = "";
});
$("mail-reply").addEventListener("click", () => {
  if (!mailOpen?.canReply) return;
  show("mail-write", true);
  $("mail-to-addr").value = mailOpen.sent ? mailOpen.to : mailOpen.from;
  $("mail-subj").value = mailOpen.subject.startsWith("Re: ") ? mailOpen.subject : `Re: ${mailOpen.subject}`;
});
$("mail-compose").addEventListener("click", () => {
  show("mail-aliases", false);
  show("mail-write", true);
});
$("mail-write").addEventListener("submit", async (e) => {
  e.preventDefault();
  const message = { do: "send", to: $("mail-to-addr").value.trim(), subject: $("mail-subj").value, body: $("mail-body").value, confirm: null };
  let sent = await mailDo(message);
  // an alias: only the mail service says whose it is, so the sender confirms
  if (sent && sent.ok === false && sent.aliasOf) {
    const yes = window.confirm(`${message.to} is an alias. Commonty cannot confirm whose it is; the mail service says it reaches ${sent.aliasOf}. Send it to ${sent.aliasOf}?`);
    sent = yes ? await mailDo({ ...message, confirm: sent.aliasOf }) : null;
  }
  if (sent?.ok) {
    $("mail-body").value = "";
    $("mail-attached").replaceChildren();
    show("mail-write", false);
    if (sent.notKept) $("mail-error").textContent = `Sent. The copy in Sent was not kept: ${sent.notKept}`;
  }
});
$("mail-attach").addEventListener("click", async () => renderAttached(await mailCall({ do: "attach" })));

async function listAliases() {
  const list = await mailDo({ do: "aliases" });
  if (!list) return;
  $("alias-list").replaceChildren(...list.map((a) => {
    const li = document.createElement("li");
    const name = document.createElement("span");
    name.textContent = a.name;
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = a.on ? "Switch off" : "Switch on";
    b.addEventListener("click", async () => { await mailDo({ do: "switchAlias", name: a.name, on: !a.on }); await listAliases(); });
    li.append(name, b);
    return li;
  }));
}
$("mail-aliases-open").addEventListener("click", () => {
  show("mail-write", false);
  show("mail-aliases", true);
  listAliases();
});
$("alias-make").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (await mailDo({ do: "makeAlias", name: $("alias-name").value.trim() })) $("alias-name").value = "";
  await listAliases();
});

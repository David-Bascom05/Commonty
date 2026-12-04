// The home screen. Everything private comes from the app through its narrow
// commands; this page holds no key and talks to nothing else
"use strict";

const invoke = window.__TAURI__.core.invoke;
const $ = (id) => document.getElementById(id);
let status = null;

function show(id, on) { $(id).hidden = !on; }

function size(n) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i ? n.toFixed(1) : n} ${units[i]}`;
}

async function refresh() {
  status = await invoke("status");
  show("join", !status.setUp);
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
}

function renderWays(ways) {
  const names = { securityKey: "Use a security key", nativePasskey: "Use a passkey" };
  const box = $("ways");
  box.replaceChildren(...ways.filter((w) => names[w]).map((w) => {
    const b = document.createElement("button");
    b.textContent = names[w];
    b.addEventListener("click", () => signIn({ way: w }));
    return b;
  }));
}

async function signIn(way) {
  $("join-error").textContent = "";
  try { await invoke("sign_in", { way }); await refresh(); }
  catch (e) { $("join-error").textContent = String(e); }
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

$("approve").addEventListener("submit", (e) => {
  e.preventDefault();
  signIn({ way: "approve", code: $("code").value.trim() });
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

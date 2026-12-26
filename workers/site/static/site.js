// commonty.org's only script: the visitor's platform for the download
// buttons and the download page's card, the docs' search and "On this
// page", and the report page's form. Every page works without it
"use strict";

const NAMES = { windows: "Windows", macos: "macOS", linux: "Linux", android: "Android" };

// the visitor's platform, or null where there is no app for it (iPhone,
// iPad, ChromeOS) or it cannot be told
function platform() {
  const ua = navigator.userAgent || "";
  const hint = (navigator.userAgentData && navigator.userAgentData.platform) || "";
  if (/android/i.test(ua) || /android/i.test(hint)) return "android";
  if (/iphone|ipad|ipod/i.test(ua) || (/macintosh/i.test(ua) && navigator.maxTouchPoints > 1)) return null;
  if (/cros/i.test(ua) || /chrome os/i.test(hint)) return null;
  if (/windows/i.test(ua) || /windows/i.test(hint)) return "windows";
  if (/mac os x|macintosh/i.test(ua) || /macos/i.test(hint)) return "macos";
  if (/linux|x11/i.test(ua) || /linux/i.test(hint)) return "linux";
  return null;
}

const os = platform();

// home: "Download for <platform>", and that platform's own button hidden
function home() {
  if (!os) return;
  for (const a of document.querySelectorAll("[data-os-cta]")) {
    a.textContent = `Download for ${NAMES[os]}`;
    a.href = `/download/#${os}`;
  }
  for (const a of document.querySelectorAll("a.outline[data-os]")) if (a.dataset.os === os) a.hidden = true;
}

// the fingerprints shown: this platform's files, or every file
let current = null;
function sums(kinds) {
  const pre = document.querySelector("[data-sums]");
  if (!pre || !current) return;
  const files = kinds.map((k) => current.files[k]).filter(Boolean);
  if (!files.length) return;
  pre.textContent = files.map((f) => `${f.name}\n${f.sha256}`).join("\n\n");
}

function recommend() {
  const card = document.querySelector("[data-rec]");
  const plat = os && document.querySelector(`section.plat[data-os="${os}"]`);
  if (!card || !plat) return;
  const file = plat.querySelector(`a[data-f="${plat.dataset.file}"]`);
  const size = plat.querySelector(`[data-s="${plat.dataset.file}"]`);
  const icon = plat.querySelector(".plat-h svg").cloneNode(true);
  icon.setAttribute("width", "44");
  icon.setAttribute("height", "44");
  card.querySelector("[data-rec-icon]").replaceChildren(icon);
  card.querySelector("[data-rec-title]").textContent = plat.dataset.title;
  card.querySelector("[data-rec-meta]").textContent = `${plat.dataset.meta} · ${size.textContent.replace(/\s*↓$/, "")}`;
  const dl = card.querySelector("[data-rec-file]");
  dl.href = file.href;
  dl.setAttribute("aria-label", `Download ${file.firstChild.textContent.trim()} for ${NAMES[os]}`);
  const alt = card.querySelector("[data-rec-alt]");
  if (plat.dataset.alt) {
    alt.textContent = plat.dataset.altLabel;
    alt.href = plat.querySelector(`a[data-f="${plat.dataset.alt}"]`).href;
    alt.hidden = false;
  }
  plat.classList.add("mine");
  card.hidden = false;
  sums([plat.dataset.file, plat.dataset.alt].filter(Boolean));
}

function download() {
  if (!document.querySelector("[data-rec]")) return;
  const baked = document.querySelector("[data-release]");
  if (baked) current = JSON.parse(baked.textContent);
  recommend();
}

// docs: search the articles' titles, headings and text
function docs() {
  const form = document.querySelector("[data-search]");
  if (!form) return;
  const input = form.querySelector("input");
  const list = form.querySelector(".results");
  let active = -1;

  // the guides' words and the app's own search over them (screens/docs/find.js)
  let ready = null;
  const load = () => {
    ready ??= Promise.all([import(form.dataset.search), fetch("/docs/search.json").then((r) => (r.ok ? r.json() : []))]);
    ready.catch(() => { ready = null; });
    return ready;
  };
  const close = () => { list.hidden = true; active = -1; input.setAttribute("aria-expanded", "false"); };
  const links = () => [...list.querySelectorAll("a")];
  const mark = (n) => {
    const all = links();
    all.forEach((a, i) => a.classList.toggle("on", i === n));
    active = n;
    if (all[n]) all[n].scrollIntoView({ block: "nearest" });
  };

  const span = (cls, pieces) => {
    const e = document.createElement("span");
    e.className = cls;
    e.append(...pieces.map((p) => {
      if (!p.hit) return p.text;
      const m = document.createElement("mark");
      m.textContent = p.text;
      return m;
    }));
    return e;
  };
  const search = async () => {
    const asked = input.value;
    if (!asked.trim()) { close(); return; }
    const [{ find }, pages] = await load();
    // typed on while they were read
    if (input.value !== asked) return;
    const items = find(pages, asked).map((f) => {
      const li = document.createElement("li");
      const a = document.createElement("a");
      const id = f.page.ids[f.head];
      a.href = id ? `${f.page.url}#${id}` : f.page.url;
      a.append(span("title", f.title), span("place", [{ text: f.page.place }]), span("text", f.text));
      li.append(a);
      return li;
    });
    if (!items.length) {
      const li = document.createElement("li");
      li.className = "none";
      li.textContent = "Nothing found";
      items.push(li);
    }
    list.replaceChildren(...items);
    list.hidden = false;
    list.scrollTop = 0;
    input.setAttribute("aria-expanded", "true");
    active = -1;
  };

  input.setAttribute("aria-expanded", "false");
  input.addEventListener("input", search);
  input.addEventListener("focus", () => { load(); if (input.value.trim()) search(); });
  input.addEventListener("keydown", (e) => {
    const all = links();
    if (e.key === "ArrowDown" && all.length) { e.preventDefault(); mark((active + 1) % all.length); }
    else if (e.key === "ArrowUp" && all.length) { e.preventDefault(); mark((active - 1 + all.length) % all.length); }
    else if (e.key === "Escape") { close(); }
  });
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const all = links();
    const go = all[active >= 0 ? active : 0];
    if (go) go.click();
  });
  document.addEventListener("click", (e) => { if (!form.contains(e.target)) close(); });
  // a place on this very page: nothing else would take the list away
  list.addEventListener("click", (e) => { if (e.target.closest("a")) close(); });
  document.addEventListener("keydown", (e) => {
    if (e.key !== "/" || e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target;
    if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || (t && t.isContentEditable)) return;
    e.preventDefault();
    input.focus();
  });
  const q = new URLSearchParams(location.search).get("q");
  if (q) { input.value = q; search(); }

  // the folders opened and closed stay so from page to page, in this tab; the
  // shown page's are open
  const KEY = "docs-folders";
  let was = {};
  try { was = JSON.parse(sessionStorage.getItem(KEY)) ?? {}; } catch { /* none kept */ }
  for (const d of document.querySelectorAll(".dnav details")) {
    if (!d.open && was[d.dataset.folder]) d.open = true;
    d.addEventListener("toggle", () => {
      was[d.dataset.folder] = d.open;
      try { sessionStorage.setItem(KEY, JSON.stringify(was)); } catch { /* this page only */ }
    });
  }

  // "On this page": the section being read
  const toc = [...document.querySelectorAll(".toc a")];
  if (!toc.length || !("IntersectionObserver" in window)) return;
  const byId = new Map(toc.map((a) => [decodeURIComponent(a.hash.slice(1)), a]));
  const seen = new Set();
  const obs = new IntersectionObserver((entries) => {
    for (const en of entries) en.isIntersecting ? seen.add(en.target.id) : seen.delete(en.target.id);
    const first = [...byId.keys()].find((id) => seen.has(id));
    if (first) toc.forEach((a) => a.classList.toggle("on", a === byId.get(first)));
  }, { rootMargin: "-70px 0px -60% 0px" });
  for (const id of byId.keys()) { const h = document.getElementById(id); if (h) obs.observe(h); }
  toc[0].classList.add("on");
}

// /add#<code>: a signed-in device's code, read by a camera app where
// Commonty did not open it itself. The code stays in the page: it is handed
// to the installed app, and only if it looks like a code
function add() {
  const open = document.querySelector("[data-open]");
  const code = location.hash.slice(1);
  if (!open || !/^[0-9A-Za-z-]{16,40}$/.test(code)) return;
  open.href = `commonty://add#${code}`;
  open.hidden = false;
}

// /report/: the answers as one text, to copy into an email. Nothing leaves
// the page. A link to it may name the address (/report/#https://...)
function report() {
  const form = document.querySelector("[data-report]");
  if (!form) return;
  const { address, kind, words } = form.elements;
  const ready = form.querySelector("[data-ready]"), text = form.querySelector("[data-text]"), said = form.querySelector("[data-said]");
  let named = "";
  try { named = decodeURIComponent(location.hash.slice(1)); } catch { /* no address there */ }
  if (/^https?:\/\//.test(named)) address.value = named.slice(0, 2000);
  form.hidden = false;
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    text.value = `Address: ${address.value.trim()}\nWhat is wrong: ${kind.value}\n\n${words.value.trim()}\n`;
    ready.hidden = false;
    said.textContent = "Not sent. Copy it into an email to abuse@commonty.org.";
    text.focus();
  });
  form.addEventListener("input", (e) => { if (e.target !== text) ready.hidden = true; });
  form.querySelector("[data-copy]").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(text.value);
      said.textContent = "Copied. Paste it into an email to abuse@commonty.org.";
    } catch {
      text.select();
      said.textContent = "Your browser did not allow copying. The text is selected: copy it yourself.";
    }
  });
}

home();
download();
docs();
add();
report();

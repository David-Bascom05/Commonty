// commonty.org's only script: the visitor's platform for the download
// buttons, the newest release on the download page, and the docs' search
// and "On this page". Every page works without it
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

const mb = (n) => `${Math.round(n / 1e6)} MB`;
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const longDate = (iso) => { const d = new Date(iso); return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`; };

// download page: a release newer than the one built in, then the card for
// this platform
function applyRelease(rel) {
  for (const el of document.querySelectorAll('[data-r="version"]')) el.textContent = rel.version;
  for (const el of document.querySelectorAll('[data-r="date"]')) { el.textContent = longDate(rel.date); el.setAttribute("datetime", rel.date.slice(0, 10)); }
  for (const el of document.querySelectorAll('[data-r="notes"]')) el.href = rel.notes;
  for (const [kind, f] of Object.entries(rel.files)) {
    for (const a of document.querySelectorAll(`a[data-f="${kind}"]`)) a.href = f.url;
    for (const s of document.querySelectorAll(`[data-s="${kind}"]`)) s.textContent = `${mb(f.size)} ↓`;
  }
  current = rel;
  sums(Object.keys(rel.files));
}

// the fingerprints shown: this platform's files, or every file
let current = null;
function sums(kinds) {
  const pre = document.querySelector("[data-sums]");
  if (!pre || !current) return;
  pre.textContent = kinds.map((k) => current.files[k]).filter(Boolean).map((f) => `${f.name}\n${f.sha256}`).join("\n\n");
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

async function download() {
  if (!document.querySelector("[data-rec]")) return;
  const baked = document.querySelector("[data-release]");
  if (baked) current = JSON.parse(baked.textContent);
  recommend();
  try {
    const res = await fetch("/release.json", { headers: { accept: "application/json" } });
    if (!res.ok) return;
    const rel = await res.json();
    const shown = document.querySelector('[data-r="version"]')?.textContent;
    if (rel && rel.version && rel.files && rel.version !== shown) {
      applyRelease(rel);
      recommend();
    }
  } catch {
    // the release built into the page stands
  }
}

// docs: search the articles' titles, headings and text
function docs() {
  const form = document.querySelector("[data-search]");
  if (!form) return;
  const input = form.querySelector("input");
  const list = form.querySelector(".results");
  let index = null, active = -1;

  const load = async () => {
    if (index) return index;
    const r = await fetch("/docs/search.json");
    index = r.ok ? await r.json() : [];
    return index;
  };
  const close = () => { list.hidden = true; active = -1; input.setAttribute("aria-expanded", "false"); };
  const links = () => [...list.querySelectorAll("a")];
  const mark = (n) => {
    const all = links();
    all.forEach((a, i) => a.classList.toggle("on", i === n));
    active = n;
    if (all[n]) all[n].scrollIntoView({ block: "nearest" });
  };

  const search = async () => {
    const q = input.value.trim().toLowerCase();
    if (!q) { close(); return; }
    const words = q.split(/\s+/);
    const hits = [];
    for (const d of await load()) {
      const hay = `${d.title} ${d.summary} ${d.text}`.toLowerCase();
      if (!words.every((w) => hay.includes(w))) continue;
      const head = d.headings.find((h) => words.some((w) => h.text.toLowerCase().includes(w)));
      const score = words.filter((w) => d.title.toLowerCase().includes(w)).length * 10 + (head ? 5 : 0);
      hits.push({ d, head, score });
    }
    hits.sort((a, b) => b.score - a.score);
    const items = hits.slice(0, 8).map(({ d, head }) => {
      const li = document.createElement("li");
      const a = document.createElement("a");
      a.href = head ? `${d.url}#${head.id}` : d.url;
      const b = document.createElement("b");
      b.textContent = head ? `${d.title} › ${head.text}` : d.title;
      const s = document.createElement("span");
      s.textContent = d.summary;
      a.append(b, s);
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
    if (go) location.href = go.href;
  });
  document.addEventListener("click", (e) => { if (!form.contains(e.target)) close(); });
  document.addEventListener("keydown", (e) => {
    if (e.key !== "/" || e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target;
    if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || (t && t.isContentEditable)) return;
    e.preventDefault();
    input.focus();
  });
  const q = new URLSearchParams(location.search).get("q");
  if (q) { input.value = q; search(); }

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

home();
download();
docs();

// git.commonty.org: public repositories, for anyone, with no account. The
// app's Git screens (screens/git/git.js) drawn from the site's own API; the
// page asks nothing of anywhere else, and offers no sign-in
"use strict";

import "../kit/header.js";
import "../kit/notice.js";
import { el } from "../kit/dom.js";
import { render, to, title, parse, webData } from "../screens/git/git.js";
import { siteHost } from "./public.js";

const header = document.getElementById("header");
const view = document.getElementById("view");

let toastTimer = 0;
function toast(text, tone = "") {
  const t = document.getElementById("toast");
  t.className = tone;
  t.replaceChildren(el("span", { className: `icon i-${tone === "error" ? "warn" : "check"}`, ariaHidden: "true" }), el("span", { text }));
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, tone === "error" ? 8000 : 4000);
}

const here = () => location.pathname + location.search;

const host = siteHost({
  web: true,
  me: () => null,
  data: webData(),
  go: (href) => { history.pushState(null, "", href); draw(); },
  // the same page at its canonical address, with no new history entry
  redirect: (href) => { history.replaceState(null, "", href); draw(); },
  toast,
  fail: (e) => toast(String(e?.message ?? e), "error"),
  rawHref: (o, r, ref, path) => `/api/v1/repos/${encodeURIComponent(o)}/${encodeURIComponent(r)}/raw?${new URLSearchParams({ ref, path })}`,
});

// the first page's title came with it, its issue's own words included
let first = true;
function draw() {
  const at = here();
  const p = parse(at);
  if (!first || document.title === "Git") document.title = p.view === "home" ? "Commonty Git: public repositories" : `${title(at)} · Commonty Git`;
  first = false;
  // the front page has its own, larger search
  header.update({ query: p.view === "search" ? p.q : "", search: p.view !== "home" });
  view.replaceChildren(render(at, host));
  window.scrollTo(0, 0);
  document.documentElement.dataset.drawn = p.view;
}

header.addEventListener("home", () => host.go(to.home()));
header.addEventListener("search", (e) => host.go(to.search(e.detail)));
window.addEventListener("popstate", draw);
draw();

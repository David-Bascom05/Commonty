// git.commonty.org: public repositories, for anyone, with no account. The
// app's Git screens (screens/git/git.js) drawn from the site's own API; the
// page asks nothing of anywhere else, and offers no sign-in
"use strict";

import "../shared/kit/header.js";
import "../shared/kit/notice.js";
import "../shared/kit/select.js";
import { tells } from "../shared/kit/failure.js";
import { toast as say } from "../shared/kit/toast.js";
import { render, to, title, parse, webData } from "../screens/git/git.js";

const header = document.getElementById("header");
const view = document.getElementById("view");

// an error's words here are the site's own or a repository's: the copied ones
// leave them out all the same
tells(() => ({ version: "git.commonty.org", system: navigator.platform, screen: parse(here()).view }));
const toast = (text, tone = "") => say(text, { tone });

const here = () => location.pathname + location.search;

const host = {
  web: true,
  me: () => null,
  data: webData(),
  go: (href) => { history.pushState(null, "", href); draw(); },
  // the same page at its canonical address, with no new history entry
  redirect: (href) => { history.replaceState(null, "", href); draw(); },
  toast,
  fail: (e) => toast(e, "error"),
  rawHref: (o, r, ref, path) => `/api/v1/repos/${encodeURIComponent(o)}/${encodeURIComponent(r)}/raw?${new URLSearchParams({ ref, path })}`,
};

function draw() {
  const at = here();
  const p = parse(at);
  document.title = `${title(at)} · Commonty Git`;
  header.update({ query: p.view === "search" ? p.q : "" });
  view.replaceChildren(render(at, host));
  window.scrollTo(0, 0);
  document.documentElement.dataset.drawn = p.view;
}

header.addEventListener("home", () => host.go(to.home()));
header.addEventListener("search", (e) => host.go(to.search(e.detail)));
window.addEventListener("popstate", draw);
draw();

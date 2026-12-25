// The site's own screens (docs/design/git-public.md): its front page, who
// wrote each line, tags, contributors, and beside the shared screens what a
// visitor can do: clone and download here, and for whatever is written, the
// way into the app. Nothing here signs anyone in
"use strict";

import { el, icon, link } from "../kit/dom.js";
import "../kit/diff.js";
import { ago, avatar, btn, copyButton, httpsOf, lang, linkBtn, loading, nothing, plural, problem, repoPage, short, starCount, to } from "../screens/git/git.js";

const APP = "https://commonty.org/download/";
const getApp = (cls = "") => el("a", { className: `gbtn ${cls}`, href: APP, text: "Get the app" });

// a command or address on one line, with its copy button
function command(text, label) {
  return el("div", { className: "cmd" }, el("code", { text }), copyButton(text, label));
}

// ---- the way into the app

// `what`: the thing to do ("Open an issue"); `where`: what to search for in
// the app; `then`: the step after it is found
function inApp(what, where, then) {
  const steps = [
    "Open Commonty and go to Git.",
    where ? el("span", {}, "Search for ", el("b", { text: where }), ".") : null,
    then,
  ].filter(Boolean);
  return el("div", { className: "in-app" },
    el("h2", { text: what }),
    el("p", { text: "Writing is done in the Commonty app, signed with your account. Reading, cloning and downloading need neither." }),
    el("ol", {}, steps.map((s) => el("li", {}, s))),
    el("div", { className: "buttons" }, getApp("primary"),
      where ? btn("Copy the name", "copy", async (e) => {
        const words = e.currentTarget.querySelector("span:last-child");
        try { await navigator.clipboard.writeText(where); words.textContent = "Copied"; } catch { /* no clipboard here */ }
      }) : null));
}

// the same as a dialog over the page
function ask(what, where, then) {
  const d = el("dialog", { className: "git need", ariaLabel: what, onclose: () => d.remove(), onclick: (e) => { if (e.target === d) d.close(); } }, inApp(what, where, then));
  d.querySelector(".buttons").append(btn("Close", "", () => d.close()));
  document.body.append(d);
  d.showModal();
}

const need = (label, iconName, what, where, then, cls = "") => {
  const b = btn(label, iconName, () => ask(what, where, then), cls);
  b.ariaHasPopup = "dialog";
  return b;
};

// an action's address opened by itself says the same as its button
function needs(what, then) {
  return (p, host, root) => repoPage(p, host, root, p.view === "newPull" ? "pulls" : "issues", (main, repo) => {
    const open = anyMember(repo.takes?.[p.view === "newPull" ? "openPulls" : "openIssues"]);
    main.append(el("section", { className: "card pad" }, open ? inApp(what, `${p.owner}/${p.repo}`, then) : el("p", { text: takesWords(repo.takes) })));
  });
}

const THEN = {
  issue: "Choose Issues, then New issue.",
  pull: "Choose Fork and push your branch to your fork. Then choose New pull request in the fork.",
  fork: "Choose Fork.",
  star: "Choose Star. Stars are public.",
  watch: "Choose what you want to hear about, beside Fork.",
};

// ---- the front page

const few = (r) => el("article", {},
  link(to.repo(r.owner, r.name), { className: "rname", text: `${r.owner}/${r.name}` }),
  r.description ? el("p", { text: r.description }) : null,
  el("div", { className: "meta" }, lang(r.language), starCount(r), r.updated ? el("span", { text: ago(r.updated) }) : null));

function home(p, host, root) {
  const input = el("input", { type: "search", name: "q", ariaLabel: "Search repositories and code", placeholder: "Search repositories and code", autocomplete: "off" });
  const chosen = el("div", { className: "chosen" }, loading());
  const way = (title, words, ...rest) => el("section", {}, el("h2", { text: title }), el("p", { text: words }), ...rest);
  root.append(el("main", { className: "front" },
    el("div", { className: "hero" },
      el("h1", { text: "Find code, clone it, and help build it" }),
      el("p", { text: "Public repositories from Commonty members. Reading and cloning need no account." }),
      el("form", { className: "find", role: "search", onsubmit: (e) => { e.preventDefault(); host.go(to.search(input.value.trim())); } },
        input, el("button", { type: "submit", text: "Search" }))),
    el("div", { className: "front-body" },
      el("div", { className: "ways" },
        way("Clone", "With the git you have. Each repository's page has its address.", command(`git clone ${location.origin}/owner/repository.git`, "Copy the command")),
        way("Take part", "Open issues and pull requests where a repository takes them. That needs an account.",
          need("How it works", "", "Take part", "", "Search for a repository, then open an issue, or fork it and open a pull request.")),
        way("Host your own", "Make private and public repositories in the Commonty app.", getApp("primary"))),
      chosen)));
  host.data.home().then((h) => {
    if (!h.total) { chosen.replaceChildren(el("div", { className: "card" }, nothing("No public repositories yet"))); return; }
    chosen.replaceChildren(
      el("section", {},
        el("div", { className: "head" }, el("h2", { text: "Changed lately" }), link(to.search(""), { className: "all", text: h.total === 1 ? "The one public repository" : `All ${h.total.toLocaleString("en-US")} repositories` })),
        el("div", { className: "card few" }, h.recent.length ? h.recent.map(few) : nothing("Nothing pushed yet")),
        h.starred?.length ? el("div", { className: "head" }, el("h2", { text: "Most starred" }), link(to.search("", "repos", { sort: "stars" }), { className: "all", text: "All by stars" })) : null,
        h.starred?.length ? el("div", { className: "card few" }, h.starred.map(few)) : null),
      el("aside", {},
        h.topics.length ? el("h2", { text: "Topics" }) : null,
        h.topics.length ? el("div", { className: "topics" }, h.topics.map((t) => link(to.search(t.name), { className: "glabel", text: t.name, title: plural(t.repos, "repository", "repositories") }))) : null,
        el("h2", { text: "Members" }),
        el("div", { className: "people" }, h.members.map((m) => link(to.profile(m.name), { className: "person" }, avatar(m.name, 28), el("b", { text: m.name }), el("span", { text: plural(m.repos, "repository", "repositories") }))))));
  }).catch((e) => chosen.replaceChildren(el("div", { className: "card" }, nothing(String(e?.message ?? e)))));
}

// ---- beside a repository's code

function star(p, repo) {
  const n = repo.stars ?? 0;
  const b = need("Star", "star", "Star this repository", `${p.owner}/${repo.name}`, THEN.star, "star");
  b.append(el("span", { className: "n", text: n.toLocaleString("en-US") }));
  b.title = plural(n, "star");
  return b;
}

// who may take part, in words: `takes` says it way by way, null while the
// repository has no place for issues yet
const NOT_YET = "Its owner has not opened it to issues or pull requests yet. You can fork it.";
const anyMember = (level) => level === "members" || level === "anyone";
function takesWords(takes) {
  if (!takes) return NOT_YET;
  const ways = [["issues", takes.openIssues], ["pull requests", takes.openPulls]];
  const open = ways.filter(([, l]) => anyMember(l)).map(([n]) => n);
  if (open.length) return `Any Commonty member may open ${open.join(" and ")} here.`;
  return ways.every(([, l]) => l === "off") ? "This repository takes no issues or pull requests here. You can fork it." : "Only this repository's own people may open issues and pull requests here. You can fork it.";
}

function archives(p, repo) {
  const ref = p.ref || repo.defaultBranch;
  const at = (kind) => `/${encodeURIComponent(p.owner)}/${encodeURIComponent(p.repo)}/archive/${ref.split("/").map(encodeURIComponent).join("/")}.${kind}`;
  return el("div", { className: "row" }, ["zip", "tar.gz"].map((k) => el("a", { className: "gbtn", href: at(k), download: "", rel: "nofollow", text: `Download ${k}` })));
}

function cloneMore(p, repo) {
  return repo.commits ? [el("span", { className: "wl", text: "Or without git" }), archives(p, repo)] : [];
}

function beside(p, main, repo) {
  if (p.view !== "code" || p.path) return;
  const name = `${p.owner}/${repo.name}`;
  const old = [...main.children];
  const facts = [lang(repo.language), ...(repo.topics ?? []).map((t) => link(to.search(t), { className: "glabel", text: t }))].filter(Boolean);
  main.classList.add("with-about");
  main.replaceChildren(el("div", { className: "about-main" }, ...old), el("aside", { className: "card about" },
    el("section", {}, el("h2", { text: "Clone" }), command(`git clone ${httpsOf(p, repo)}`, "Copy the command"), repo.commits ? archives(p, repo) : null),
    el("section", {}, el("h2", { text: "Take part" }), el("p", { text: takesWords(repo.takes) }),
      el("div", { className: "row" },
        anyMember(repo.takes?.openIssues) ? need("New issue", "issue", "Open an issue", name, THEN.issue) : null,
        anyMember(repo.takes?.openPulls) ? need("New pull request", "pull", "Open a pull request", name, THEN.pull) : null,
        need("Fork", "fork", "Fork this repository", name, THEN.fork),
        need("Watch", "bell", "Watch this repository", name, THEN.watch))),
    facts.length ? el("section", {}, el("h2", { text: "About" }), el("div", { className: "topics" }, facts)) : null));
}

// ---- an issue's or pull request's page

function threadEnd(p, t) {
  const name = `${p.owner}/${p.repo}`;
  if (t.state === "merged") return [];
  const may = t.takes?.[t.kind === "pull" ? "commentPulls" : "commentIssues"];
  if (!anyMember(may)) return [el("div", { className: "card pad say" }, el("span", { text: may === "off" ? "This repository takes no comments here." : "Only this repository's own people may write here." }))];
  if (t.locked) return [el("div", { className: "card pad say" }, el("span", { text: "This conversation is locked." }))];
  const pull = t.kind === "pull";
  const what = pull ? "Comment or review" : "Comment";
  return [el("div", { className: "card pad say" }, el("span", { text: "Comments are written in the Commonty app." }),
    need(what, "reply", what, name, `Choose ${pull ? "Pull requests" : "Issues"}, then #${t.number}.`, "primary"))];
}

function threadSide(p, t) {
  if (t.kind !== "pull" || t.state === "merged" || !t.head) return [];
  const [o, r] = t.headRepo?.split("/") ?? [p.owner, p.repo];
  // a branch's name may hold what a shell would read as its own
  const head = /^[\w./-]+$/.test(t.head) && !t.head.startsWith("-") ? t.head : `'${t.head.replaceAll("'", "'\\''")}'`;
  const line = `git fetch ${location.origin}/${encodeURIComponent(o)}/${encodeURIComponent(r)}.git ${head}`;
  return [el("section", { className: "card tside" }, el("h2", { text: "Try it" }), command(line, "Copy the command"))];
}

let host = null;
function threadBelow(p, t) {
  if (t.kind !== "pull") return [];
  const box = el("section", { className: "changes" }, loading());
  host.data.pullDiff(p.owner, p.repo, t.number).then((d) => {
    if (d.gone) { box.replaceChildren(el("h2", { text: "Changes" }), el("div", { className: "card" }, nothing("The branch is gone, and with it what it changed"))); return; }
    const [o, r] = t.headRepo?.split("/") ?? [p.owner, p.repo];
    const adds = d.files.reduce((n, f) => n + (f.additions ?? 0), 0);
    const dels = d.files.reduce((n, f) => n + (f.deletions ?? 0), 0);
    box.replaceChildren(
      el("h2", { text: plural(d.commits.length, "commit") }),
      el("div", { className: "card" }, d.commits.map((c) => el("div", { className: "crow" }, el("div", { className: "what" },
        link(to.commit(o, r, c.id), { className: "cmsg", text: c.summary, title: c.summary }),
        el("span", { className: "by" }, el("b", { text: c.author?.name ?? "" }), el("span", { text: ago(c.author?.time) }))),
      link(to.commit(o, r, c.id), { className: "id", text: short(c.id) })))),
      el("div", { className: "stats" }, el("b", { text: plural(d.files.length, "file changed", "files changed") }), el("span", { className: "adds", text: `+${adds}` }), el("span", { className: "dels", text: `−${dels}` })),
      ...d.files.map((f) => el("c-diff", { file: f })),
      d.truncated ? el("c-notice", { text: "More changed than is shown here." }) : "");
  }).catch((e) => box.replaceChildren(el("div", { className: "card" }, nothing(String(e?.message ?? e)))));
  return [box];
}

// ---- tags, contributors, blame

function tags(p, h, root) {
  repoPage(p, h, root, "tags", (main) => {
    const list = el("div", { className: "card" }, loading());
    main.append(el("div", { className: "tools" }, el("h1", { text: "Tags" })), list);
    h.data.tags(p.owner, p.repo).then((all) => {
      const at = (t, kind) => `/${encodeURIComponent(p.owner)}/${encodeURIComponent(p.repo)}/archive/${t.split("/").map(encodeURIComponent).join("/")}.${kind}`;
      list.replaceChildren(...(all.length ? all.map((t) => el("div", { className: "brow tag" },
        el("span", { className: "bname" }, link(to.tree(p.owner, p.repo, t.name, ""), { className: "mono", text: t.name, title: t.name })),
        t.commit ? link(to.commit(p.owner, p.repo, t.commit.id), { className: "cmsg", text: t.commit.summary, title: t.commit.summary }) : el("span"),
        el("span", { className: "when", text: ago(t.commit?.committer?.time) }),
        el("span", { className: "end" }, ["zip", "tar.gz"].map((k) => el("a", { href: at(t.name, k), download: "", rel: "nofollow", text: k })))))
        : [nothing("No tags yet")]));
    }).catch((e) => problem(e, root));
  });
}

function contributors(p, h, root) {
  repoPage(p, h, root, "contributors", (main) => {
    const list = el("div", { className: "card" }, loading());
    const said = el("p", { className: "muted", text: "By the names in the commits. A commit's name is what its writer set in git, not a checked username." });
    main.append(el("div", { className: "tools" }, el("h1", { text: "Contributors" })), said, list);
    h.data.contributors(p.owner, p.repo).then((c) => {
      list.replaceChildren(...(c.contributors.length ? c.contributors.map((x) => el("div", { className: "crow" }, avatar(x.name, 28),
        el("div", { className: "what" }, el("b", { text: x.name }), el("span", { className: "by", text: `Last commit ${ago(x.last)}` })),
        el("span", { text: plural(x.commits, "commit") }))) : [nothing("No commits yet")]));
      if (c.total > c.contributors.length) list.after(el("p", { className: "muted", text: `And ${(c.total - c.contributors.length).toLocaleString("en-US")} more.` }));
    }).catch((e) => problem(e, root));
  });
}

function blame(p, h, root) {
  repoPage(p, h, root, "code", (main, repo, ref) => {
    const body = el("div", { className: "card blame" }, loading());
    main.append(el("div", { className: "tools" }, el("h1", { className: "mono", text: p.path }), el("span", { className: "grow" }),
      linkBtn(to.blob(p.owner, p.repo, p.ref, p.path), "File", "file"), linkBtn(to.commits(p.owner, p.repo, p.ref, p.path), "History", "clock")), body);
    h.data.blame(p.owner, p.repo, ref, p.path).then((b) => {
      body.replaceChildren(...b.runs.map((r) => el("div", { className: "run" },
        el("div", { className: "why" }, link(to.commit(p.owner, p.repo, r.id), { text: r.summary, title: r.summary }), el("span", { text: `${r.author}, ${ago(r.time)}` })),
        el("div", { className: "lines" }, b.lines.slice(r.start - 1, r.start - 1 + r.count).map((t, i) => el("div", { className: "line" },
          el("span", { className: "n", text: String(r.start + i) }), el("span", { className: "t", text: t || " " })))))));
      if (!b.runs.length) body.replaceChildren(nothing("An empty file"));
    }).catch((e) => body.replaceChildren(nothing(String(e?.message ?? e))));
  });
}

// what the site adds to the shared screens' host
export function siteHost(base) {
  host = {
    ...base,
    screens: { home, tags, contributors, blame, newIssue: needs("Open an issue", THEN.issue), newPull: needs("Open a pull request", THEN.pull) },
    beside, star, cloneMore, threadEnd, threadSide, threadBelow,
    imageHref: (o, r, ref, path) => `/api/v1/repos/${encodeURIComponent(o)}/${encodeURIComponent(r)}/image?${new URLSearchParams({ ref, path })}`,
  };
  return host;
}

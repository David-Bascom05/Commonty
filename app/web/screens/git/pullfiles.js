// A pull request's Files: every file it changes as a commit shows them, all
// at once or one alone, with the conversations on their lines (docs/design/
// git.md, Pages)
"use strict";

import { el, link } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/diff.js";
import "../../kit/field.js";
import "../../kit/notice.js";

const key = (old, line) => `${old ? "old" : "new"} ${line}`;

// The conversations on lines, each its first comment and the answers to it
export function conversations(t) {
  const on = (t.comments ?? []).filter((c) => c.line);
  return on.filter((c) => c.line.path).map((c) => ({ first: c, path: c.line.path, old: Boolean(c.line.old), line: c.line.line, rev: c.line.rev,
    answers: on.filter((a) => a.line.reply === c.id) }));
}

// the address of the file just chosen in the list: brought to the top once it is drawn
let chosen = null;

// `t` the pull request, `d` its change; `comment` draws one comment, `act`
// runs what is asked and reads the pull request again, `at` is the address
// of one file alone, or of all without one
export function pullFiles({ p, host, t, d, comment, act, at, bytes }) {
  const rev = (t.revisions ?? []).length;
  const talks = conversations(t);
  // what is shown is the newest revision, or a line would be another line
  const newest = d.rev ? d.rev === rev : d.head === t.revisions?.at(-1)?.head;
  const canTalk = newest && t.verified !== false && t.state !== "merged" && t.canTalk !== false && (!t.locked || t.canManage);

  // one form at a time, words kept while the page is not left
  const form = (label, send, close) => {
    const words = el("c-field", { label, lines: 3, bare: true, placeholder: "Leave a comment (Markdown)" });
    const go = el("c-button", { type: "submit", label });
    return el("form", { className: "line-form", onsubmit: async (e) => {
      e.preventDefault();
      if (!words.value.trim()) { words.error = "Say something first"; return; }
      go.disabled = true;
      try { await send(words.value); } catch (x) { words.error = x; go.disabled = false; return; }
      act(async () => {}, "Commented");
    } }, words, el("div", { className: "buttons" }, go, el("c-button", { label: "Cancel", variant: "quiet", onclick: close })));
  };

  const conversation = (c) => {
    const box = el("div", { className: "line-talk" }, comment(c.first, false), ...c.answers.map((a) => comment(a, false)));
    const tools = el("div", { className: "buttons" });
    const mayResolve = t.canManage || t.mine || c.first.author === (host.person ?? host.me)();
    if (canTalk) tools.append(el("c-button", { label: "Reply", variant: "quiet", size: "small", onclick: () => {
      const f = form("Reply", (text) => host.data.lineComment(p.owner, p.repo, p.number, { reply: c.first.id, text }), () => f.replaceWith(tools));
      tools.replaceWith(f);
      f.querySelector("c-field").focus();
    } }));
    if (mayResolve && !c.first.resolved) tools.append(el("c-button", { label: "Resolve", variant: "quiet", size: "small",
      onclick: () => act(() => host.data.setIssue(p.owner, p.repo, p.number, "resolve", "on", c.first.id), "Resolved") }));
    box.append(tools);
    return c.first.resolved ? el("details", { className: "line-done" }, el("summary", { text: `Resolved: a conversation of ${c.first.author}'s` }), box) : box;
  };

  const file = (f) => {
    const mine = talks.filter((c) => c.path === f.path || (c.old && c.path === f.oldPath));
    const lines = new Set((f.hunks ?? []).flatMap((h) => h.lines ?? []).flatMap((l) => [...(l.old ? [key(true, l.old)] : []), ...(l.new ? [key(false, l.new)] : [])]));
    const here = mine.filter((c) => c.rev === rev && lines.has(key(c.old, c.line)));
    const apart = mine.filter((c) => !here.includes(c));
    const plain = () => el("c-diff", { file: f, talk: {
      at: (old, line) => here.filter((c) => c.old === old && c.line === line).map(conversation),
      ask: canTalk ? (old, line, close) => form("Comment", (text) => host.data.lineComment(p.owner, p.repo, p.number, { path: old ? f.oldPath ?? f.path : f.path, line, old, text }), close) : null,
    } });
    // a file with a viewer of its own, before and after, as in a commit: in
    // a repository of the member's own
    const shown = (p.owner === host.me?.() ? host.changed : null)?.({ id: `${d.from} ${d.head}`, name: f.path, from: f.oldPath, text: !f.binary, plain,
      old: f.status === "added" || !d.from ? null : bytes(d.from, f.oldPath ?? f.path), now: f.status === "deleted" ? null : bytes(d.head, f.path),
      shapes: { old: bytes(d.from, f.oldPath ?? f.path, true), now: bytes(d.head, f.path, true) }, beside: (path, side) => bytes(side === "old" ? d.from : d.head, path)() }) ?? plain();
    return el("section", { className: "pull-file" }, shown,
      apart.length ? el("div", { className: "card line-apart" }, ...apart.map((c) => el("div", {},
        el("span", { className: "note", text: c.rev === rev ? `Line ${c.line}` : `Line ${c.line} of revision ${c.rev}` }), conversation(c)))) : null);
  };

  if (d.gone) return el("div", { className: "card" }, el("div", { className: "empty", text: "The branch is gone, and with it what it changed" }));
  if (!d.files.length) return el("div", { className: "card" }, el("div", { className: "empty", text: "Nothing changed" }));
  const sum = (k) => d.files.reduce((n, f) => n + (f[k] ?? 0), 0);
  const counts = (f) => [el("span", { className: "adds", text: `+${f.additions ?? 0}` }), el("span", { className: "dels", text: `−${f.deletions ?? 0}` })];
  const one = d.files.find((f) => f.path === p.file);
  const row = (href, on, name, f) => link(href, { className: "pull-file-row", ariaCurrent: on ? "page" : null, title: name }, el("span", { className: "name", text: name }), ...counts(f));
  const all = { additions: sum("additions"), deletions: sum("deletions") };
  // comments on files the newest revision no longer changes
  const lost = talks.filter((c) => !d.files.some((f) => c.path === f.path || (c.old && c.path === f.oldPath)));
  const list = el("nav", { className: "card pull-list", ariaLabel: "Files" },
    row(at(), !one, d.files.length === 1 ? "1 file" : `All ${d.files.length.toLocaleString("en-US")} files`, all),
    ...d.files.map((f) => row(at(f.path), f === one, f.path, f)));
  list.addEventListener("go", (e) => { chosen = e.detail; });
  const shown = (one ? [one] : d.files).map(file);
  if (one && chosen === at(one.path)) requestAnimationFrame(() => { const top = shown[0].firstElementChild; if (top.bring) top.bring(); else shown[0].scrollIntoView({ block: "start" }); });
  chosen = null;
  return el("div", { className: "pull-files" }, list,
    el("div", { className: "pull-changes" }, ...shown,
      d.more ?? d.truncated ? el("c-notice", { text: "More changed than is shown here." }) : null,
      !one && lost.length ? el("div", { className: "card line-apart" }, ...lost.map((c) => el("div", {}, el("span", { className: "note", text: `${c.path}, line ${c.line} of revision ${c.rev}` }), conversation(c)))) : null));
}

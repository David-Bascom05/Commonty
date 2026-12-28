// A repository's releases (docs/design/ci.md, Releases): each with its notes
// and files. The owner makes, changes and deletes them here, keeps one as a
// draft, and adds files; a public one's files have addresses that stay
"use strict";

import { el, icon, link } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import { says } from "../../kit/failure.js";
import "../../kit/badge.js";
import "../../kit/button.js";
import "../../kit/field.js";

const enc = (path) => path.split("/").map(encodeURIComponent).join("/");
// where a release's file is read by anyone, `tag` null for the newest's
export const fileAt = (site, tag, name) => `${site}/releases/${tag === null ? "latest/download" : `download/${enc(tag)}`}/${encodeURIComponent(name)}`;
// the one the newest address gives: neither a draft nor a pre-release
export const newestOf = (all) => all.find((r) => !r.draft && !r.prerelease) ?? null;

// files to be off the boxes that one still has, or may have: until then
// anyone who has the link may read them there
export const stillThere = (names) => {
  const one = names.length === 1;
  const which = names.slice(0, 3).join(", ") + (names.length > 3 ? ` and ${names.length - 3} more` : "");
  return `${which} ${one ? "is" : "are"} not off every box yet and may still be downloaded. Commonty removes ${one ? "it" : "them"} when every box is back.`;
};

// the last argument: what the other pages of a repository use too (git.js)
export function releasesPage(p, host, main, repo, { to, ago, size, wrong, loading, nothing, askDelete, fileOf, httpsOf }) {
  const mine = !host.web && !host.readOnly && p.owner === host.me();
  const site = repo.public ? httpsOf(p, repo).replace(/\.git$/, "") : "";
  const list = el("div", { className: "rels" }, el("div", { className: "card" }, loading()));
  const making = el("div");
  let all = [];

  const took = (r) => { all = [r, ...all.filter((x) => x.tag !== r.tag)].sort((a, b) => b.created - a.created); draw(); };
  const copy = async (text) => {
    try { await navigator.clipboard.writeText(text); host.toast("Copied the link"); } catch (e) { host.fail(e); }
  };

  // a release written or changed: `rel` null for a new one
  const form = (rel, close) => {
    const tag = rel ? null : el("c-select", { label: "Tag" });
    const name = el("c-field", { label: "Name", value: rel?.name ?? "", maxlength: 1024 });
    const notes = el("c-field", { label: "Notes", value: rel?.notes ?? "", lines: 8, placeholder: "What changed (Markdown)" });
    const pre = el("c-check", { label: "Pre-release", checked: Boolean(rel?.prerelease) });
    const said = el("span", { className: "said", role: "alert" });
    if (tag) {
      host.data.tags(p.owner, p.repo).then((t) => {
        const free = t.filter((x) => !all.some((r) => r.tag === x.name));
        tag.options = free.length ? free.map((x) => ({ value: x.name })) : [{ value: "", label: t.length ? "Every tag has a release" : "Push a tag first" }];
      }).catch((e) => says(said, e));
    }
    const send = (label, variant, draft) => {
      const b = el("c-button", { label, variant, onclick: async () => {
        const at = rel ? rel.tag : tag.value;
        if (!at) { said.textContent = "Push a tag first"; return; }
        b.busy = true;
        try {
          const r = await host.data.newRelease(p.repo, at, name.value.trim(), notes.value, pre.checked, draft);
          close();
          took(r);
          host.toast(draft ? "Draft saved" : rel && !rel.draft ? "Saved" : `Published ${r.tag}`);
        } catch (e) { says(said, e); }
        b.busy = false;
      } });
      return b;
    };
    return el("form", { className: "card rel-form", onsubmit: (e) => e.preventDefault() }, tag, name, notes, pre, said,
      el("div", { className: "buttons" },
        ...(rel && !rel.draft ? [send("Save", "primary", false)] : [send("Publish", "primary", false), send("Save draft", "secondary", true)]),
        el("c-button", { label: "Cancel", variant: "quiet", onclick: close })));
  };

  const fileRow = (rel, a) => {
    const act = async (what) => { try { await what(); } catch (e) { host.fail(e); } };
    const save = () => act(async () => host.toast(`Saved to ${(await host.data.saveRelease(p.repo, rel.tag, a.name)).path}`));
    const items = () => [
      ...(site && !rel.draft ? [{ label: "Copy link", icon: "copy", onpick: () => copy(fileAt(site, rel.tag, a.name)) }] : []),
      ...(site && newestOf(all) === rel ? [{ label: "Copy link to the newest", icon: "copy", onpick: () => copy(fileAt(site, null, a.name)) }] : []),
      ...(mine ? [{ label: "Delete", icon: "trash", danger: true, onpick: () => {
        row.replaceChildren(el("span", { className: "ask", text: `Delete ${a.name}?` }), el("span", { className: "grow" }),
          el("c-button", { label: "Keep", variant: "secondary", size: "small", onclick: draw }),
          el("c-button", { label: "Delete", variant: "danger", size: "small", onclick: () => act(async () => { took(await host.data.removeReleaseFile(p.repo, rel.tag, a.name)); host.toast(`Deleted ${a.name}`); }) }));
      } }] : []),
    ];
    const more = el("c-iconbutton", { icon: "more", label: `More for ${a.name}`, size: "small" });
    import("../../kit/iconbutton.js").then(() => import("../../kit/menu.js")).then(({ menuButton }) => menuButton(more, items)).catch(host.fail);
    const row = el("div", { className: "asset" }, icon("file", 16),
      fileOf(host, p, host.web && a.url ? { ...a, url: fileAt(`/${enc(p.owner)}/${enc(p.repo)}`, rel.tag, a.name) } : a, mine ? save : null),
      el("span", { className: "grow" }), el("span", { className: "size", text: size(a.size) }), items().length ? more : null);
    return row;
  };

  const card = (rel) => {
    const box = el("section", { className: "card rel", id: rel.tag });
    const show = () => {
      const add = el("c-button", { label: "Add files", icon: "upload", variant: "secondary", size: "small", onclick: async () => {
        add.busy = true;
        try { const r = await host.data.addReleaseFiles(p.repo, rel.tag); if (r) { took(r); return; } } catch (e) { host.fail(e); }
        add.busy = false;
      } });
      const files = rel.assets ?? [];
      box.replaceChildren(...[
        el("div", { className: "rel-head" },
          el("h2", { text: rel.name || rel.tag }),
          link(to.tree(p.owner, p.repo, rel.tag, ""), { className: "mono tag", text: rel.tag }),
          rel.draft ? el("c-badge", { text: "Draft", tone: "grey" }) : null,
          rel.prerelease ? el("c-badge", { text: "Pre-release", tone: "amber" }) : null,
          !rel.draft && newestOf(all) === rel ? el("c-badge", { text: "Newest", tone: "green" }) : null,
          el("span", { className: "grow" }),
          el("span", { className: "when", text: ago(rel.created) }),
          mine ? add : null,
          mine ? el("c-iconbutton", { icon: "pen", label: `Change ${rel.tag}`, size: "small", onclick: () => box.replaceChildren(form(rel, show)) }) : null,
          mine ? askDelete("Delete", "release", async () => {
            try { await host.data.deleteRelease(p.repo, rel.tag); all = all.filter((x) => x.tag !== rel.tag); host.toast(`Deleted ${rel.tag}`); draw(); }
            catch (e) { host.fail(e); }
          }) : null),
        rel.notes ? el("div", { className: "notes" }, markdown(rel.notes)) : null,
        files.length ? el("div", { className: "assets" }, ...files.map((a) => fileRow(rel, a))) : null,
        rel.behind?.length ? el("p", { className: "behind", role: "status", text: stillThere(rel.behind) }) : null,
      ].filter(Boolean));
    };
    show();
    return box;
  };
  // what someone is writing in one release stays while another changes
  const draw = () => {
    const open = new Map([...list.querySelectorAll(".rel")].filter((b) => b.querySelector(".rel-form")).map((b) => [b.id, b]));
    list.replaceChildren(...(all.length ? all.map((r) => open.get(r.tag) ?? card(r)) : [el("div", { className: "card" }, nothing("No releases yet"))]));
  };

  const close = () => making.replaceChildren();
  main.append(el("div", { className: "tools" }, el("h1", { text: "Releases" }), el("span", { className: "grow" }),
    mine ? el("c-button", { label: "New release", icon: "plus", onclick: () => (making.firstChild ? close() : making.append(form(null, close))) }) : null), making, list);
  host.data.releases(p.owner, p.repo).then((r) => { all = r; draw(); }).catch((e) => list.replaceChildren(el("div", { className: "card" }, wrong(e))));
}

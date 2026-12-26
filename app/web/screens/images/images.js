// Computers → Images (docs/design/images.md, The UI): the image library,
// the fleet's and the member's own; a new image saved here or taken from a
// file in one of their repositories; an image's versions, definition and
// who may use it. Every read is drawn from the last answer and read again
// behind it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import "../../kit/badge.js";
import { invoke, go, fail, toast } from "../../app.js";

// the library is the member's own, whatever space the header shows
const git = (action) => invoke("git", { action, space: "" });

const OS = { nixos: "NixOS", ubuntu: "Ubuntu", debian: "Debian", fedora: "Fedora", windows: "Windows" };
const SEEN = { me: "Only me", organisation: "Organisation", public: "Public" };
const BASES = [["nixos-25.11", "NixOS 25.11"], ["ubuntu-24.04", "Ubuntu 24.04"], ["windows-11", "Windows 11"]];
const STARTERS = {
  "nixos-25.11": "base: nixos-25.11\nuse: [computers]\npackages: [git, vim]\n",
  "ubuntu-24.04": "base: ubuntu-24.04\nuse: [computers]\npackages: [build-essential, git]\nsetup:\n  - name: Hello\n    run: echo hello\n",
  "windows-11": "base: windows-11\nuse: [ci]\npackages: [Git.Git@2.47.1]\nsetup:\n  - name: Hello\n    run: Write-Output hello\n    shell: pwsh\n",
};

let known = null;
async function load() {
  const r = await git({ do: "library" });
  known = r.images ?? [];
  return known;
}

const when = (t) => (t ? new Date(t * 1000).toLocaleDateString() : "");
function source(img) {
  const s = img.source ?? {};
  if (s.kind === "fleet") return "Commonty";
  if (s.kind === "saved") return "Saved";
  return `${s.repo}:${s.path}`;
}

// how it stands on the member's own boxes, and on how many boxes it is ready
const WORD = { waiting: "Waiting", building: "Building", ready: "Ready", failed: "Failed", cannot: "Cannot build here" };
function builds(img) {
  const b = img.builds ?? [];
  const ready = img.ready ?? 0;
  if (!b.length && !ready) return el("span", { className: "spec", text: "Not built on a box yet" });
  return el("span", { className: "img-builds" },
    ...b.map((x) => el("span", { className: `state-word ${x.state}`, title: x.reason ?? "",
      text: `${x.box}${x.use === "ci" ? " (CI)" : ""}: ${WORD[x.state] ?? x.state}${x.reason ? ` · ${x.reason}` : ""}` })),
    ready ? el("span", { className: "spec", text: `Ready on ${ready} ${ready === 1 ? "box" : "boxes"}` }) : null);
}

function row(img) {
  const v = img.versions?.[0];
  return el("button", { type: "button", className: "img-row", onclick: () => go("computerImage", { id: img.id }) },
    el("span", { className: "tile" }, icon("box", 22)),
    el("span", { className: "who" },
      el("span", { className: "name", text: img.id }),
      el("span", { className: "spec", text: [OS[img.base] ?? img.base, source(img), SEEN[img.visibility], v ? `v${v.n}` : ""].filter(Boolean).join(" · ") }),
      img.description ? el("span", { className: "spec", text: img.description }) : null),
    el("span", { className: "grow" }),
    builds(img));
}

function field(label, input, wide) {
  return el("label", { className: `cfield${wide ? " wide" : ""}` }, el("span", { className: "lab", text: label }), input);
}

function select(name, options, value) {
  return el("select", { name }, ...options.map(([v, t]) => el("option", { value: v, text: t, selected: v === value })));
}

// a new image: written here, or a file in one of the member's repositories
function newForm(done) {
  const wrap = el("div", { className: "cnew img-new" });
  const kind = select("kind", [["saved", "Write it here"], ["git", "From a file in Git"]], "saved");
  const body = el("div", { className: "img-new-body" });
  const draw = () => body.replaceChildren(kind.value === "saved" ? savedForm(done) : gitForm(done));
  kind.onchange = draw;
  wrap.append(field("New image", kind), body);
  draw();
  return wrap;
}

function savedForm(done) {
  const name = el("input", { type: "text", required: true, maxLength: 40, pattern: "[a-z0-9]([a-z0-9-]*[a-z0-9])?", autocomplete: "off", spellcheck: false, autofocus: true });
  const base = select("base", BASES, "ubuntu-24.04");
  const text = el("textarea", { className: "img-yaml", rows: 14, spellcheck: false, value: STARTERS["ubuntu-24.04"] });
  base.onchange = () => { text.value = STARTERS[base.value]; };
  const make = el("button", { type: "submit", text: "Save image" });
  const form = el("form", { className: "img-form", onsubmit: async (e) => {
    e.preventDefault();
    make.disabled = true;
    try {
      const img = await git({ do: "librarySave", definition: `name: ${name.value}\n${text.value}`, visibility: "me", note: "" });
      known = null;
      done();
      go("computerImage", { id: img.id });
    } catch (x) { make.disabled = false; fail(x); }
  } },
  el("div", { className: "img-fields" }, field("Name", name), field("Base", base)),
  field("Packages and setup", text, true),
  el("div", { className: "cacts" }, el("button", { type: "button", className: "quiet", text: "Cancel", onclick: done }), make));
  return form;
}

function gitForm(done) {
  const repo = el("select", { name: "repo", required: true }, el("option", { value: "", text: "Loading…" }));
  const path = el("input", { type: "text", required: true, value: ".commonty/images/", spellcheck: false });
  const branch = el("input", { type: "text", required: true, value: "main", spellcheck: false });
  const follow = el("input", { type: "checkbox", checked: true });
  const make = el("button", { type: "submit", text: "Add to library" });
  invoke("git", { action: { do: "repos" }, space: "" }).then((list) => {
    const mine = (Array.isArray(list) ? list : list?.repos ?? []);
    repo.replaceChildren(...mine.map((r) => el("option", { value: r.name, text: r.name })));
    const first = mine[0];
    if (first) branch.value = first.defaultBranch ?? "main";
    repo.onchange = () => { branch.value = mine.find((r) => r.name === repo.value)?.defaultBranch ?? branch.value; };
  }).catch(fail);
  const form = el("form", { className: "img-form", onsubmit: async (e) => {
    e.preventDefault();
    make.disabled = true;
    try {
      const img = await git({ do: "libraryAdd", repo: repo.value, path: path.value, ref: branch.value, follow: follow.checked ? branch.value : null, visibility: "me" });
      known = null;
      done();
      go("computerImage", { id: img.id });
    } catch (x) { make.disabled = false; fail(x); }
  } },
  el("div", { className: "img-fields" }, field("Repository", repo), field("File", path, true), field("Branch", branch)),
  el("label", { className: "check" }, follow, "Take new commits on this branch"),
  el("div", { className: "cacts" }, el("button", { type: "button", className: "quiet", text: "Cancel", onclick: done }), make));
  return form;
}

export const computerImages = {
  frame: "app",
  service: "Computers",
  search: false,
  render() {
    const page = el("div", { className: "computers-page images-page" });
    const forms = el("div");
    const fleet = el("section", { className: "img-list" });
    const mine = el("section", { className: "img-list" });
    const draw = (list) => {
      const ours = list.filter((i) => i.source?.kind === "fleet");
      const own = list.filter((i) => i.source?.kind !== "fleet");
      fleet.replaceChildren(el("h2", { text: "Commonty" }), ...ours.map(row));
      mine.replaceChildren(el("h2", { text: "Mine" }), ...(own.length ? own.map(row) : [el("p", { className: "empty", text: "No images of your own yet." })]));
    };
    const open = () => {
      if (forms.firstChild) return;
      forms.replaceChildren(newForm(() => forms.replaceChildren()));
      forms.querySelector("[autofocus]")?.focus();
    };
    page.append(el("div", { className: "ctop" },
      el("button", { type: "button", className: "back quiet", onclick: () => go("computers") }, icon("back"), "Computers"),
      el("h1", { text: "Images" }), el("span", { className: "grow" }),
      el("button", { type: "button", className: "newc", onclick: open }, icon("plus"), "New image")),
    forms, mine, fleet);
    if (known) draw(known);
    load().then(draw).catch(fail);
    return page;
  },
};

export const computerImage = {
  frame: "app",
  service: "Computers",
  search: false,
  render(p) {
    const root = el("div", { className: "computers-page images-page" });
    const draw = (img) => {
      if (!img) { go("computerImages"); return; }
      const own = img.source?.kind !== "fleet";
      const newest = img.versions?.[0];
      const def = el("pre", { className: "img-def mono", text: "Loading…" });
      const shown = { n: newest?.n ?? 1 };
      const readDef = () => git({ do: "libraryDefinition", id: img.id, version: shown.n })
        .then((r) => { def.textContent = r.definition; }).catch((e) => { says(def, e); });
      const change = (what) => git({ do: "libraryChange", name: img.name, change: what }).then((x) => { known = null; draw(x); toast("Saved"); }, fail);
      const edit = () => {
        const text = el("textarea", { className: "img-yaml", rows: 16, spellcheck: false, value: def.textContent });
        const note = el("input", { type: "text", maxLength: 500, placeholder: "What changed" });
        const save = el("button", { type: "button", text: "Save version" });
        save.onclick = async () => {
          save.disabled = true;
          try { const x = await git({ do: "librarySave", definition: text.value, note: note.value }); known = null; draw(x); }
          catch (e) { save.disabled = false; fail(e); }
        };
        def.replaceWith(el("div", { className: "img-form" }, text, el("div", { className: "cacts" }, note,
          el("button", { type: "button", className: "quiet", text: "Cancel", onclick: () => draw(img) }), save)));
      };
      const update = el("button", { type: "button", text: "Update from Git" });
      update.onclick = async () => {
        update.disabled = true;
        try { const x = await git({ do: "libraryUpdate", name: img.name }); known = null; draw(x); toast(x.versions[0].n === newest?.n ? "Already the newest" : `Version ${x.versions[0].n}`); }
        catch (e) { update.disabled = false; fail(e); }
      };
      const remove = el("c-row", { icon: "trash", title: "Delete", meta: "Computers on it keep their version until they are reset",
        action: "Delete", danger: true, confirm: "Delete this image?" });
      remove.onaction = () => change({ deleted: true }).then(() => go("computerImages"));
      const s = img.source ?? {};
      root.replaceChildren(el("div", { className: "computer-page" },
        el("button", { type: "button", className: "back quiet", onclick: () => go("computerImages") }, icon("back"), "Images"),
        el("div", { className: "cpanel" },
          el("span", { className: "tile big" }, icon("box", 36)),
          el("div", { className: "body" },
            el("h2", { text: img.id }),
            el("p", { className: "desc", text: [OS[img.base] ?? img.base, img.uses?.map((u) => (u === "ci" ? "CI" : "Computers")).join(" and "), img.description].filter(Boolean).join(" · ") }),
            el("p", { className: "desc", text: s.kind === "git" ? `${s.repo}:${s.path} · ${s.follow ? `following ${s.follow}` : "pinned"}` : source(img) }),
            img.labels?.length ? el("p", { className: "desc" }, "runs-on: ", ...img.labels.map((l) => el("code", { text: `${l} ` }))) : null,
            el("div", { className: "row" },
              own ? el("span", { className: "spec", text: SEEN[img.visibility] }) : null,
              own && s.kind === "git" ? update : null,
              own && s.kind === "saved" ? el("button", { type: "button", className: "quiet", text: "Edit", onclick: edit }) : null),
            builds(img))),
        el("section", {},
          el("h2", { text: "Versions" }),
          el("div", { className: "img-versions" }, ...(img.versions ?? []).map((v) => el("button", { type: "button", className: `img-version${v.n === shown.n ? " on" : ""}`,
            onclick: (e) => { shown.n = v.n; root.querySelectorAll(".img-version").forEach((b) => b.classList.toggle("on", b === e.currentTarget)); readDef(); } },
          el("b", { text: `v${v.n}` }), el("span", { className: "spec", text: [v.commit?.slice(0, 8), when(v.made), v.note].filter(Boolean).join(" · ") })))),
          def),
        own ? remove : null));
      readDef();
    };
    const find = (l) => l.find((x) => x.id === p.id);
    if (known && find(known)) draw(find(known));
    load().then((l) => draw(find(l))).catch(fail);
    return root;
  },
};

export const screens = { computerImages, computerImage };

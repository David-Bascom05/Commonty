// NASes (docs/design/nas.md): one is added by a text pasted into it, its
// folders are opened to the person's own devices and read, and it is taken away
"use strict";

import { el, icon } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import { invoke, go, fail, toast, size, when } from "../../app.js";

const ask = (action) => invoke("nas", { action });

const KINDS = {
  synology: { name: "Synology", path: "/volume1/films", steps: ["Open Container Manager. Under Image, choose Add, From file, and pick the image file.", "Under Project, choose Create, then Create docker-compose.yml, and paste this text."] },
  qnap: { name: "QNAP", path: "/share/films", steps: ["Open Container Station. Under Images, choose Import and pick the image file.", "Under Applications, choose Create and paste this text."] },
  truenas: { name: "TrueNAS", path: "/mnt/tank/films", steps: ["In System, Shell: sudo docker load -i followed by the image file's path.", "Under Apps, choose Discover, then Install via YAML, and paste this text."] },
  unraid: { name: "Unraid", path: "/mnt/user/films", steps: ["In the terminal: docker load -i followed by the image file's path.", "With the Compose Manager plugin, add a stack and paste this text."] },
  omv: { name: "OpenMediaVault", path: "/srv/films", steps: ["In a terminal: docker load -i followed by the image file's path.", "Under Services, Compose, Files, add a file and paste this text."] },
  other: { name: "Another with Docker", path: "/home/ann/films", steps: ["In a terminal: docker load -i followed by the image file's path.", "Save this text as compose.yaml, then run docker compose up -d beside it."] },
};

const state = (n) => (n.up === false ? { badge: "Away", badgeTone: "grey" } : {});

// for Settings, Hardware
export function nasSection() {
  const card = el("div", { className: "card rows" }, el("div", { className: "empty", text: "Loading…" }));
  let again = 0;
  const draw = async () => {
    clearTimeout(again);
    let list;
    try { list = (await ask({ do: "all" })).all; }
    catch (e) { says(card, e); return; }
    if (!list.length) { card.replaceChildren(el("div", { className: "empty", text: "No NAS yet" })); return; }
    card.replaceChildren(...list.map((n) => el("c-row", { icon: "box", title: n.name, ...state(n), action: "Open", onaction: () => go("nas", { key: n.key }) })));
    if (list.some((n) => n.asking)) again = setTimeout(() => { if (card.isConnected) draw(); }, 1500);
  };
  draw();
  return el("section", { className: "sect" },
    el("div", { className: "sect-head" }, el("h2", { text: "NAS" }),
      el("div", { className: "buttons" }, el("c-button", { label: "Add a NAS", variant: "secondary", size: "small", onclick: () => go("nasAdd") }))),
    card);
}

const toHardware = () => { go("settings", { tab: "hardware" }); return true; };

function page(back, title, ...children) {
  return el("div", { className: "flow wide nas" },
    el("div", {}, el("button", { type: "button", className: "back-link", onclick: back.go }, icon("back"), back.label)), // the .back-link of every app (app.css): no part of the kit yet
    el("div", { className: "card-in" }, el("h1", { text: title }), ...children));
}

// what goes wrong is said in the page, beside what was pressed
async function busy(button, problem, fn) {
  button.disabled = true;
  problem.hidden = true;
  try { await fn(); }
  catch (e) { problem.failure = e; problem.hidden = false; }
  finally { button.disabled = false; }
}

let waiting = 0;
const nasAdd = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    let users = {};
    ask({ do: "all" }).then((a) => { users = Object.fromEntries(a.kinds.map((k) => [k.kind, k.user])); user.value ||= users[kind.value] ?? ""; }, fail);
    const kind = el("c-select", { label: "Your NAS", value: "synology", options: Object.entries(KINDS).map(([value, k]) => ({ value, label: k.name })) });
    const name = el("c-field", { label: "Name", placeholder: "Attic", maxlength: 40 });
    const folders = el("c-field", { label: "Folders", line: "Each one's full path on the NAS, one on a line. They are opened to read, never to change.", placeholder: KINDS.synology.path, lines: 3, mono: true });
    const user = el("c-field", { label: "Runs as", line: "The user and group on the NAS who may read these folders", mono: true });
    kind.addEventListener("change", () => { user.value = users[kind.value] ?? ""; const box = folders.querySelector("textarea"); if (box) box.placeholder = KINDS[kind.value].path; });
    const problem = el("c-notice", { tone: "warn", hidden: true });
    const make = el("c-button", { label: "Make the text", type: "submit", full: true });
    const form = el("form", { noValidate: true, onsubmit: (e) => { e.preventDefault(); busy(make, problem, begin); } }, kind, name, folders, user, make, problem);
    const first = el("c-stage", { n: 1, title: "Which NAS, and which folders", body: form });
    const second = el("c-stage", { n: 2, title: "Start it on the NAS", state: "later" });
    const third = el("c-stage", { n: 3, title: "Let it in", state: "later" });

    const begin = async () => {
      const made = await ask({ do: "begin", name: name.value, user: user.value, paths: folders.value.split("\n") });
      const [load, paste] = KINDS[kind.value].steps;
      const again = el("c-button", { label: "Change", variant: "secondary", size: "small", onclick: () => { clearTimeout(waiting); first.update({ state: "now", body: form }); second.update({ state: "later", body: null }); third.update({ state: "later", body: null }); } });
      first.update({ state: "done", body: el("div", { className: "nas-made" }, el("span", { className: "text", text: `${name.value.trim()}, ${KINDS[kind.value].name}` }), again) });
      second.update({ state: "now", body: el("div", { className: "nas-steps" },
        el("span", { className: "text", text: "The image file is commonty-nas-x86_64.tar.gz for an Intel or AMD NAS, commonty-nas-arm64.tar.gz for an ARM one." }),
        kind.value === "other" ? null : el("c-notice", { text: `Not tried on a real ${KINDS[kind.value].name} yet.` }),
        el("ol", {}, el("li", { text: load }), el("li", { text: paste })),
        el("c-codebox", { value: made.text }),
        el("span", { className: "text", text: "The text works once and for an hour. Show it to nobody." })) });
      third.update({ state: "now", body: el("c-notice", { tone: "wait", text: `Waiting for ${name.value.trim()}` }) });
      clearTimeout(waiting);
      waiting = setTimeout(look, 3000);
    };
    const look = async () => {
      let n = null;
      try { n = await ask({ do: "waiting" }); } catch { n = null; } // asked again in a moment, and what stays wrong shows as waiting
      if (!waiting) return;
      if (!n) { waiting = setTimeout(look, 4000); return; }
      const wrong = el("c-notice", { tone: "warn", hidden: true });
      const allow = el("c-button", { label: "Allow", full: true, onclick: () => busy(allow, wrong, async () => {
        const { key } = await ask({ do: "allow", key: n.key });
        toast(`${name.value.trim()} added`);
        go("nas", { key });
      }) });
      second.update({ state: "done" });
      third.update({ body: el("div", { className: "nas-steps" },
        el("span", { className: "text", text: "Its code. Allow it only if the NAS's log shows the same one." }),
        el("span", { className: "nas-code mono", text: n.code }),
        el("span", { className: "text", text: n.folders.length ? `Folders: ${n.folders.join(", ")}` : "It was given no folders" }),
        el("span", { className: "text", text: "It will hold a list of your devices, their names too, to know who may open its folders. Whoever can get into the NAS can read that list." }),
        allow, wrong) });
    };
    waiting = 0;
    return page({ label: "Settings", go: toHardware }, "Add a NAS", first, second, third);
  },
  leave() { clearTimeout(waiting); waiting = 0; },
  back: toHardware,
};

const inside = (path, name) => (path ? `${path}/${name}` : name);
const upOf = (p) => (p.path ? { ...p, path: p.path.includes("/") ? p.path.slice(0, p.path.lastIndexOf("/")) : "" } : { key: p.key });

// one NAS: its folders, each open or closed
function whole(p) {
  const body = el("div", { className: "nas-one" }, el("div", { className: "empty", text: "Loading…" }));
  const title = el("h1", { text: "NAS" });
  let again = 0, shown = "";
  const draw = async () => {
    clearTimeout(again);
    let n;
    try { n = (await ask({ do: "all" })).all.find((x) => x.key === p.key); }
    catch (e) { says(body, e); return; }
    if (n) again = setTimeout(() => { if (body.isConnected) draw(); }, n.asking ? 1500 : 15000);
    const now = JSON.stringify(n ?? null);
    if (now === shown) return;
    shown = now;
    if (!n) { body.replaceChildren(el("div", { className: "empty", text: "This NAS was taken away" })); return; }
    title.textContent = n.name;
    const row = (f) => {
      const on = n.open.includes(f);
      const t = el("c-toggle", { label: f, checked: on });
      t.addEventListener("change", async (e) => {
        try { await ask({ do: "set", key: n.key, folder: f, on: e.detail }); draw(); }
        catch (err) { t.checked = !e.detail; fail(err); }
      });
      return el("c-row", { icon: "folder", title: f, end: t, ...(on ? { action: "Open", onaction: () => go("nas", { key: n.key, folder: f }) } : {}) });
    };
    const named = el("c-row", { icon: "box", title: n.name, ...state(n), action2: "Rename", rename: true, action: "Remove", danger: true,
      confirm: `Your devices stop opening ${n.name}. Its files stay on it.`, meta: `Code ${n.code}` });
    named.onrename = async (name) => { try { await ask({ do: "set", key: n.key, name }); await draw(); } catch (e) { fail(e); } };
    named.onaction = async () => { try { await ask({ do: "remove", key: n.key }); toast(`${n.name} removed`); toHardware(); } catch (e) { fail(e); } };
    body.replaceChildren(
      el("div", { className: "card rows" }, named),
      el("h2", { text: "Folders open to your devices" }),
      n.folders.length ? el("div", { className: "card rows" }, ...n.folders.map(row)) : el("div", { className: "empty", text: "It was given no folders" }));
  };
  draw();
  return el("div", { className: "flow wide nas" },
    el("div", {}, el("button", { type: "button", className: "back-link", onclick: toHardware }, icon("back"), "Settings")), // the .back-link of every app (app.css): no part of the kit yet
    el("div", { className: "card-in" }, title, body));
}

// what is in one of its folders
function folder(p) {
  const card = el("div", { className: "card rows" }, el("div", { className: "empty", text: "Loading…" }));
  const foot = el("div", { className: "nas-foot", role: "status" });
  let saving = 0;
  const path = p.path ?? "";
  const save = async (name, row) => {
    row.update({ action: "Saving…" });
    const look = async () => {
      let s = null;
      try { [s] = (await ask({ do: "all" })).saving; } catch { s = null; } // only how far it is: the save says itself what goes wrong
      if (saving && s?.size) foot.textContent = `${s.name}: ${size(s.done)} of ${size(s.size)}`;
      if (saving) saving = setTimeout(look, 1000);
    };
    saving = setTimeout(look, 1000);
    try { if ((await ask({ do: "save", key: p.key, folder: p.folder, path: inside(path, name) })).ok) toast(`${name} saved`); }
    catch (e) { fail(e); }
    clearTimeout(saving);
    saving = 0;
    foot.textContent = "";
    row.update({ action: "Save" });
  };
  const rowOf = (e) => {
    if (e.dir) return el("c-row", { icon: "folder", title: e.name, action: "Open", onaction: () => go("nas", { ...p, path: inside(path, e.name) }) });
    const row = el("c-row", { icon: "file", title: e.name, meta: `${size(e.size)} · ${when(e.changed)}`, action: "Save" });
    row.onaction = () => save(e.name, row);
    return row;
  };
  const read = async (after) => {
    let l;
    try { l = await ask({ do: "list", key: p.key, folder: p.folder, path, after }); }
    catch (e) { if (after) fail(e); else says(card, e); return; }
    if (!after) card.replaceChildren();
    card.append(...l.entries.map(rowOf));
    if (l.more) {
      const more = el("c-row", { icon: "more", title: "More", action: "Show", onaction: async () => { await read(l.last); more.remove(); } });
      card.append(more);
    } else if (!card.children.length) card.replaceChildren(el("div", { className: "empty", text: "Nothing in it" }));
  };
  read("");
  const label = path ? (path.includes("/") ? path.split("/").at(-2) : p.folder) : "The NAS";
  return page({ label, go: () => go("nas", upOf(p)) }, path ? path.split("/").at(-1) : p.folder, card, foot);
}

let at = {};
const nas = {
  frame: "app",
  service: "Settings",
  sub: true,
  render(p) { at = p; return p.folder ? folder(p) : whole(p); },
  back() { if (at.folder) { go("nas", upOf(at)); return true; } return toHardware(); },
};

export const screens = { nas, nasAdd };

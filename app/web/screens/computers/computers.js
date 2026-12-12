// Computers (docs/design/compute.md, Remote computers): the member's own
// Linux machines on the fleet. The list is drawn from the last answer and
// refreshed behind it; a computer's page looks again while an order is
// with its box, and the app asks the controller at most once a minute
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast } from "../../app.js";

const ask = (action) => invoke("computers", { action });
// the last answer, so the page draws at once
let known = null;
// the next look while an order is with its box; none once the page is left
let timer = 0;

const WORDS = {
  running: ["Running", "ok"], starting: ["Starting", "working"], stopping: ["Stopping", "working"],
  stopped: ["Stopped", "off"], failed: ["Failed", "broken"], trash: ["In Trash", "off"], purging: ["Purging", "working"],
};
const busy = (c) => ["starting", "stopping", "purging"].includes(c.state);
function stateWord(c) {
  const [label, tone] = WORDS[c.state] ?? [c.state, "off"];
  return el("span", { className: `state-word ${tone}`, role: "status", text: label });
}
const spec = (c) => `${c.cores} ${c.cores === 1 ? "core" : "cores"} · ${c.memory} GB${c.box ? ` · ${c.box}` : ""}`;

async function load() {
  const r = await ask({ do: "list" });
  known = r.computers;
  return known;
}

function card(c) {
  return el("button", { type: "button", className: "computer", onclick: () => go("computer", { id: c.id }) },
    el("span", { className: "tile" }, icon("laptop", 22)),
    el("span", { className: "who" },
      el("span", { className: "name", text: c.name }),
      stateWord(c),
      el("span", { className: "spec", text: spec(c) })));
}

function select(name, label, options, value) {
  return el("label", { className: "cfield" }, el("span", { className: "lab", text: label }),
    el("select", { name }, ...options.map(([v, t]) => el("option", { value: String(v), text: t, selected: v === value }))));
}

// a new computer: its name and size, and where it may run
function newForm(done) {
  const name = el("input", { type: "text", name: "name", required: true, maxLength: 40, autocomplete: "off", spellcheck: false,
    pattern: "[a-z0-9]([a-z0-9-]*[a-z0-9])?", autofocus: true });
  const make = el("button", { type: "submit", text: "Create" });
  const form = el("form", { className: "cnew", onsubmit: async (e) => {
    e.preventDefault();
    const v = Object.fromEntries(new FormData(form));
    make.disabled = true;
    try {
      const c = await ask({ do: "create", name: v.name, os: "nixos", cores: Number(v.cores), memory: Number(v.memory),
        disk: Number(v.disk), home: Number(v.home), where: v.where });
      known = [...(known ?? []), c];
      done();
      go("computer", { id: c.id });
    } catch (err) { fail(err); make.disabled = false; }
  } },
    el("label", { className: "cfield wide" }, el("span", { className: "lab", text: "Name" }), name),
    select("cores", "Cores", [[0.5, "½"], [1, "1"], [2, "2"], [4, "4"]], 1),
    select("memory", "Memory", [[1, "1 GB"], [2, "2 GB"], [4, "4 GB"], [8, "8 GB"]], 2),
    select("disk", "System disk", [[8, "8 GB"], [16, "16 GB"], [32, "32 GB"], [64, "64 GB"]], 16),
    select("home", "Home disk", [[4, "4 GB"], [8, "8 GB"], [32, "32 GB"], [128, "128 GB"]], 8),
    select("where", "Runs on", [["any", "Any box"], ["mine", "My hardware only"]], "any"),
    el("div", { className: "cacts" }, el("button", { type: "button", className: "quiet", text: "Cancel", onclick: done }), make));
  return form;
}

function trashRow(c, again) {
  const row = el("c-row", { icon: "laptop", title: c.name, meta: c.state === "purging" ? "Purging" : spec(c),
    action: c.state === "purging" ? "" : "Purge", danger: true, confirm: "Purge? Its disks are erased.",
    action2: c.state === "purging" ? "" : "Restore" });
  row.onaction = () => ask({ do: "purge", id: c.id }).then(() => toast(`${c.name} purged`)).then(again, fail);
  row.onaction2 = () => ask({ do: "restore", id: c.id }).then(again, fail);
  return row;
}

export const computers = {
  frame: "app",
  service: "Computers",
  search: false,
  render() {
    const page = el("div", { className: "computers-page" });
    const top = el("div", { className: "ctop" });
    const forms = el("div");
    const grid = el("div", { className: "computers" });
    const trash = el("section", { className: "ctrash", hidden: true });
    const none = el("p", { className: "empty", text: "No computers yet.", hidden: true });
    const draw = (list) => {
      // a late answer for a page already left
      if (!page.isConnected && page.querySelector(".computer, c-row")) return;
      const live = list.filter((c) => !["trash", "purging"].includes(c.state));
      const gone = list.filter((c) => ["trash", "purging"].includes(c.state));
      grid.replaceChildren(...live.map(card));
      none.hidden = live.length > 0;
      trash.hidden = gone.length === 0;
      trash.replaceChildren(el("h2", { text: "Trash" }), ...gone.map((c) => trashRow(c, again)));
      clearTimeout(timer);
      if (list.some(busy)) timer = setTimeout(again, 20000);
    };
    const again = () => load().then(draw).catch(fail);
    const open = () => {
      if (forms.firstChild) return;
      forms.replaceChildren(newForm(() => forms.replaceChildren()));
      forms.querySelector("[autofocus]")?.focus();
    };
    top.append(el("h1", { text: "Computers" }),
      el("button", { type: "button", className: "newc", onclick: open }, icon("plus"), "New computer"));
    page.append(top, forms, none, grid, trash);
    if (known) draw(known);
    again();
    return page;
  },
  leave() { clearTimeout(timer); },
};

export const computer = {
  frame: "app",
  service: "Computers",
  search: false,
  render(p) {
    const root = el("div", { className: "computers-page" });
    const draw = (c) => {
      if (!root.isConnected && root.childElementCount) return;
      clearTimeout(timer);
      if (!c) { go("computers"); return; }
      const act = (label, what, quiet) => el("button", { type: "button", className: quiet ? "quiet" : "", text: label,
        onclick: (e) => { e.target.disabled = true; ask({ do: what, id: c.id }).then(refresh, (err) => { fail(err); e.target.disabled = false; }); } });
      const remove = el("c-row", { icon: "laptop", title: "Delete", meta: "To Trash, where it can be restored or purged",
        action: "Delete", danger: true, confirm: "Delete? It stops and goes to Trash." });
      remove.onaction = () => ask({ do: "delete", id: c.id }).then(() => go("computers"), fail);
      const login = `${c.user}@${c.address}`;
      root.replaceChildren(el("div", { className: "computer-page" },
        el("button", { type: "button", className: "back quiet", onclick: () => go("computers") }, icon("back"), "Computers"),
        el("div", { className: "cpanel" },
          el("span", { className: "tile big" }, icon("laptop", 36)),
          el("div", { className: "body" },
            el("h2", { text: c.name }),
            el("p", { className: "desc" }, stateWord(c), ` · NixOS · ${spec(c)}`),
            c.failed ? el("p", { className: "why", text: c.failed }) : null,
            el("div", { className: "join" }, el("span", { className: "lab", text: "SSH" }), copyable(login)),
            el("div", { className: "row" },
              c.state === "running" || c.state === "starting" ? act("Stop", "stop", true)
                : c.state === "stopped" || c.state === "failed" ? act("Start", "start") : null))),
        c.state === "trash" || c.state === "purging" ? null : remove));
      if (busy(c)) timer = setTimeout(refresh, 20000);
    };
    const find = (l) => l.find((x) => x.id === p.id);
    const refresh = () => load().then((l) => draw(find(l))).catch(fail);
    const c = known && find(known);
    if (c) draw(c);
    refresh();
    return root;
  },
  leave() { clearTimeout(timer); },
};

function copyable(value) {
  const input = el("input", { type: "text", readOnly: true, value, ariaLabel: "SSH", size: Math.min(48, Math.max(16, value.length)) });
  return el("span", { className: "copy" }, input, el("button", { type: "button", className: "quiet", text: "Copy", onclick: async (e) => {
    try { await navigator.clipboard.writeText(value); } catch { input.select(); }
    e.target.textContent = "Copied";
    setTimeout(() => { e.target.textContent = "Copy"; }, 1200);
  } }));
}

export const screens = { computers, computer };

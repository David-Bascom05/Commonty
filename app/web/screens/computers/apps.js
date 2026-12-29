// One-click apps on a computer (app/computers/src/apps.rs): what there is,
// what is on it and how far that is. The computer does the work, and goes on
// with it when this page is left
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, go, fail, toast } from "../../app.js";

const ask = (action) => invoke("computers", { action });
const BUSY = { installing: "Installing", updating: "Updating", removing: "Removing", starting: "Starting" };
let timer = 0;
export function forgetApps() {
  clearTimeout(timer);
  timer = 0;
}
window.addEventListener("commonty-locked", forgetApps);

// the menu's code is read when first needed
const more = (items) => {
  const b = el("c-iconbutton", { icon: "more", label: "More" });
  import("../../kit/iconbutton.js").then(() => import("../../kit/menu.js")).then((m) => m.menuButton(b, items, { align: "end" })).catch(fail);
  return b;
};

export const computerApps = {
  frame: "app",
  service: "Computers",
  search: false,
  changed() { /* the page looks again by itself */ },
  render({ id, name }) {
    clearTimeout(timer);
    const list = el("div", {});
    const root = el("div", { className: "cp-page" },
      el("c-button", { className: "cp-back", variant: "secondary", size: "tiny", icon: "back", label: name, onclick: () => go("computer", { id }) }),
      el("h1", { text: "Apps" }), list);
    const doing = new Set(); // asked for, and not answered yet
    let was = "", last = null;

    // one thing asked of the computer, then what it says now
    const tell = async (a, what, extra = {}) => {
      doing.add(a.id);
      draw();
      try { await ask({ do: what, id, app: a.id, ...extra }); } catch (e) { fail(`${a.name}: ${e}`); }
      doing.delete(a.id);
      await look();
    };
    // the way there first: the app opens only what it has a way to
    const open = async (a) => {
      try {
        await ask({ do: "reach", id });
        if (a.web) { await invoke("computer_open", { id, port: a.port }); return; }
        const { here } = await ask({ do: "reachOpen", id, port: a.port });
        await navigator.clipboard.writeText(`127.0.0.1:${here}`);
        toast(`Copied 127.0.0.1:${here}`);
      } catch (e) { fail(`Could not open ${a.name}: ${e}`); }
    };
    const password = async (a) => {
      try { await navigator.clipboard.writeText((await ask({ do: "appPassword", id, app: a.id })).password); toast("Password copied"); } catch (e) { fail(`Could not copy the password: ${e}`); }
    };
    const remove = (a) => {
      const wipe = el("c-toggle", { label: "Delete its data too", checked: false });
      const p = popup({ title: `Remove ${a.name}?`, className: "small",
        body: el("div", { className: "cp-with" }, el("span", {}, el("span", { className: "lab", text: "Delete its data too" }),
          el("span", { className: "note", text: `Otherwise it stays in apps/${a.id}, and is there when you install it again` })), wipe),
        foot: [el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }),
          el("c-button", { label: "Remove", variant: "danger", onclick: () => { p.close(); tell(a, "appRemove", { wipe: wipe.checked }); } })] });
    };

    const button = (label, onclick, variant = "secondary") => el("c-button", { label, size: "small", variant, onclick });
    const row = (a) => {
      const has = a.password ? [{ label: "Copy password", onpick: () => password(a) }] : [];
      const removing = { label: "Remove", danger: true, onpick: () => remove(a) };
      const end = doing.has(a.id) || BUSY[a.state]
        ? [el("span", { className: "cp-quiet", role: "status" }, el("span", { className: "c-spin", ariaHidden: "true" }), `${BUSY[a.state] ?? "Asking"}…`)]
        : { none: () => [Object.assign(button("Install", () => tell(a, "appInstall")), { disabled: Boolean(a.not) })],
            running: () => [button(a.web ? "Open" : "Copy address", () => open(a)), more([...has, { label: "Stop", onpick: () => tell(a, "appStop") }, removing])],
            stopped: () => [button("Start", () => tell(a, "appStart")), more([...has, removing])],
            down: () => [button("Start", () => tell(a, "appStart")), more([...has, removing])],
            gone: () => [button("Install again", () => tell(a, "appInstall")), more([removing])],
            failed: () => [button("Try again", () => tell(a, "appInstall")), more([removing])] }[a.state]();
      const says = a.why || a.not || { down: "Not running", stopped: "Stopped", gone: "Its data is here; the system was reset" }[a.state];
      return el("c-row", { icon: "cube", title: a.name, meta: [says ?? a.about, !says && a.user && a.state === "running" ? `user ${a.user}` : null].filter(Boolean).join(" · "),
        end: el("span", { className: "cp-acts" }, ...end) });
    };
    const draw = () => {
      if (!last) return;
      const is = JSON.stringify([last, [...doing]]);
      if (is === was) return;
      was = is;
      if (last.not) { list.replaceChildren(el("p", { className: "cp-quiet", text: last.not })); return; }
      const on = last.apps.filter((a) => a.state !== "none"), rest = last.apps.filter((a) => a.state === "none");
      const part = (title, l) => l.length ? [el("h2", { text: title }), el("div", { className: "card rows" }, ...l.map(row))] : [];
      list.replaceChildren(el("div", { className: "cp-apps" }, ...part(`On ${name}`, on), ...part("To install", rest)));
    };
    const look = async () => {
      clearTimeout(timer);
      try { last = await ask({ do: "apps", id }); } catch (e) {
        if (!root.isConnected) return;
        // what was read stays; with nothing read, the page says why
        if (!last) list.replaceChildren(el("c-notice", { tone: "warn", failure: e }), el("c-button", { label: "Try again", onclick: () => { wait(); look(); } }));
        else timer = setTimeout(look, 8000);
        return;
      }
      if (!root.isConnected) return;
      draw();
      timer = setTimeout(look, last.apps.some((a) => BUSY[a.state]) ? 4000 : 15000);
    };
    const wait = () => list.replaceChildren(el("p", { className: "cp-quiet", role: "status" }, el("span", { className: "c-spin", ariaHidden: "true" }), " Connecting…"));
    wait();
    queueMicrotask(look);
    return root;
  },
  leave() { clearTimeout(timer); },
};

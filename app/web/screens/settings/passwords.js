// Settings, Passwords (docs/design/passwords.md; David's design of
// 2026-12-20): how long Passwords stays open, the Bitwarden apps (the
// server's address, sign-ins waiting, apps signed in, the stores trusting
// this device); and the PIN step a Bitwarden app's sign-in asks for,
// wherever the window is
"use strict";

import { el, icon } from "../../kit/dom.js";
import "../../kit/codebox.js";
import "../../kit/pin.js";
import { popup } from "../../kit/popup.js";
import { invoke, fail, toast } from "../../app.js";
import { lockCard } from "../signin/signin.js";

const ask = (action) => invoke("passwords", { action });

function section(title, body, ...buttons) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body, ...buttons);
}

const rows = (...children) => el("div", { className: "card rows" }, ...children);

const trustWords = (t) => ({
  trusted: "Trusted",
  notTrusted: "Not yet",
  busy: t.why,
  unavailable: t.why,
})[t.state] ?? t.state;

const STAY = [[60, "1 hour"], [15, "15 minutes"], [240, "4 hours"], [0, "Until Commonty locks"]];

// a Bitwarden app asks to sign in: the PIN step, as Commonty's own lock
// card over the page (David's design, 2026-12-20); Cancel refuses it
function pinStep({ id, app }) {
  document.querySelector(".locked.over")?.remove();
  let veil;
  const close = () => { veil.remove(); document.removeEventListener("keydown", esc, true); };
  const cancel = el("button", { type: "button", className: "link", text: "Cancel", onclick: async () => {
    close();
    try { await ask({ do: "refuse", id }); } catch (e) { fail(e); }
  } });
  const esc = (e) => { if (e.key === "Escape") cancel.click(); };
  veil = el("div", { className: "locked over", role: "dialog", ariaLabel: `Unlock Passwords for Bitwarden ${app}` }, lockCard({
    id: "passwords-pin",
    state: `Passwords · Bitwarden ${app}`,
    below: [cancel],
    unlock: async (pin) => {
      await ask({ do: "approve", id, pin });
      close();
      toast(`Bitwarden ${app} signed in`);
    },
  }));
  document.addEventListener("keydown", esc, true);
  document.body.append(veil);
  veil.querySelector("c-pin, c-button")?.focus?.();
}

window.addEventListener("commonty-passwords-ask", (e) => pinStep(e.detail));
window.addEventListener("commonty-passwords-code", (e) => {
  popup({ title: "Bitwarden verification code", body: el("c-codebox", { value: e.detail.code }) });
});

export function passwordsTab() {
  const body = el("div", { className: "tab passwords-tab" }, el("div", { className: "empty", text: "Loading…" }));
  let page = "main";
  let last = null;
  const act = async (action, done) => {
    try { draw(await ask(action)); if (done) toast(done); }
    catch (e) { fail(e); }
  };
  // Passwords settings (David's design, 2026-12-20): one column
  const main = (s) => {
    const toggle = el("c-toggle", { label: "Passwords on this device", checked: s.on });
    toggle.addEventListener("change", (e) => act({ do: "turn", on: e.detail }));
    const list = [el("c-row", { icon: "password", title: "Passwords on this device", end: toggle })];
    if (s.on && !s.setUp) {
      const setUp = el("c-row", { icon: "laptop", title: "Bitwarden apps", action: "Set up" });
      setUp.onaction = () => act({ do: "setUp" }, "Set up");
      list.push(setUp);
    }
    if (s.on && s.setUp) {
      const stay = el("select", { ariaLabel: "Stay open after unlock" }, ...STAY.map(([m, words]) => el("option", { value: String(m), text: words, selected: s.minutes === m })));
      stay.addEventListener("change", async () => {
        try { await invoke("set_setting", { name: "passwordsMinutes", value: Number(stay.value) }); toast("Saved"); }
        catch (e) { fail(e); }
      });
      list.push(el("c-row", { icon: "clock", title: "Stay open after unlock", end: stay }));
      const icons = el("c-toggle", { label: "Show website icons", checked: s.icons !== false });
      icons.addEventListener("change", async (e) => {
        const on = e.detail;
        try { await invoke("set_setting", { name: "passwordsIcons", value: on }); toast("Saved"); }
        catch (err) { icons.checked = !on; fail(err); }
      });
      list.push(el("c-row", { icon: "globe", title: "Show website icons", meta: "Each site's own icon, fetched by this device", end: icons }));
      const n = s.signedIn.length;
      const apps = el("c-row", { icon: "laptop", title: "Bitwarden apps", meta: s.running ? (n ? `${n} signed in` : "None signed in") : s.problem ?? "Stopped", action: "Open" });
      apps.onaction = () => { page = "apps"; draw(last); };
      list.push(apps);
      if (s.open) {
        const close = el("c-row", { icon: "lock", title: "Open now", action: "Close" });
        close.onaction = () => act({ do: "close" }, "Closed");
        list.push(close);
      }
    }
    return [section("Passwords", rows(...list))];
  };
  // Bitwarden apps: the address, sign-ins waiting, the apps signed in, the stores that trust this device
  const apps = (s) => {
    const back = el("button", { type: "button", className: "back-link", onclick: () => { page = "main"; draw(last); } }, icon("back"), "Passwords");
    const parts = [back, section("Server address for this device", el("c-codebox", { value: s.address }),
      el("p", { className: "meta", text: "In the Bitwarden app: Self-hosted → paste → Log in with SSO." }))];
    if (s.waiting.length) {
      parts.push(section("Asking to sign in", rows(...s.waiting.map(([id, app]) => {
        const r = el("c-row", { icon: "laptop", title: `Bitwarden ${app} wants to sign in`, action: "Allow with PIN", action2: "Deny" });
        r.onaction = () => pinStep({ id, app });
        r.onaction2 = () => act({ do: "refuse", id }, "Denied");
        return r;
      }))));
    }
    const signed = s.signedIn.map(([session, app, device]) => {
      const r = el("c-row", { icon: "laptop", title: `Bitwarden ${app}`, meta: device, action: "Sign out" });
      r.onaction = () => act({ do: "signOut", session }, "Signed out");
      return r;
    });
    parts.push(section("Signed in", signed.length ? rows(...signed) : el("div", { className: "empty", text: "None" })));
    const stores = s.stores.map((st) => el("c-row", { icon: st.trust.state === "trusted" ? "check" : "warn", title: st.name, meta: trustWords(st.trust) }));
    const cli = el("c-row", { icon: "terminal", title: "Bitwarden command line", meta: "NODE_EXTRA_CA_CERTS", action: "Save certificate" });
    cli.onaction = async () => {
      try { const r = await ask({ do: "authorityFile" }); toast(`Saved ${r.file}`); }
      catch (e) { fail(e); }
    };
    const again = el("c-button", { label: "Trust", variant: "secondary", size: "small", onclick: () => act({ do: "trust" }) });
    parts.push(section("Trusted by", rows(...stores, cli), s.stores.some((st) => st.trust.state !== "trusted") ? again : null));
    const remove = el("c-row", { icon: "trash", title: "Remove from this device", action: "Remove", danger: true, confirm: "Remove the Bitwarden apps' server and certificate from this device?" });
    remove.onaction = async () => { page = "main"; await act({ do: "remove" }, "Removed"); };
    parts.push(section("This device", rows(remove)));
    return parts;
  };
  const draw = (s) => {
    last = s;
    if (!s.supported) {
      body.replaceChildren(el("div", { className: "empty", text: "Not on this system yet" }));
      return;
    }
    if (page === "apps" && !(s.on && s.setUp)) page = "main";
    body.replaceChildren(...(page === "apps" ? apps(s) : main(s)));
  };
  ask({ do: "status" }).then(draw).catch((e) => {
    body.replaceChildren(el("div", { className: "empty", text: "Passwords could not be read" }));
    fail(e);
  });
  return body;
}

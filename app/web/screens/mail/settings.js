// Mail's own settings page (docs/design/email.md), opened from Mail's menu and from
// Manage addresses under its folders: the member's addresses, the username and its
// aliases, each on or off, and a new one.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, go, status, toast } from "../../app.js";
import { appSettings, section, block, toggle } from "../appsettings.js";

const ask = (action) => invoke("mail", { action });
const full = (name) => `${name}@${status.mailDomain}`;

// a new address: what is typed and four letters of its own, so that nobody guesses it
function makeForm() {
  const suffix = Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => "abcdefghjkmnpqrstvwxyz23456789"[b % 30]).join("");
  const problem = el("c-notice", { tone: "warn", hidden: true });
  const name = el("c-field", { id: "alias-name", label: "New address", placeholder: "shopping" });
  const make = el("form", { className: "addr-form", noValidate: true },
    name, el("span", { className: "suffix", text: `.${full(suffix)}` }), el("c-button", { label: "Make address", type: "submit" }), problem);
  make.addEventListener("submit", async (e) => {
    e.preventDefault();
    problem.hidden = true;
    const prefix = name.value.trim().toLowerCase();
    if (!/^[a-z0-9][a-z0-9-]{0,30}$/u.test(prefix)) { problem.text = "Letters, numbers and hyphens."; problem.hidden = false; return; }
    try {
      await ask({ do: "makeAlias", name: `${prefix}.${suffix}` });
      toast(`${full(`${prefix}.${suffix}`)} made`);
      if (make.isConnected) go("mailSettings");
    } catch (err) { problem.failure = err; problem.hidden = false; }
  });
  return make;
}

const turn = async (name, on) => {
  try { await ask({ do: "switchAlias", name, on }); toast(on ? "Address on" : "Address off"); return on; }
  catch (e) { fail(e); return !on; }
};

export const mailSettings = appSettings({ app: "mail", label: "Mail", load: async () => {
  const aliases = await ask({ do: "aliases" });
  return [
    section("Your addresses", el("c-row", { icon: "at", title: full(status.username), badge: "Main" }),
      ...aliases.map((a) => el("c-row", { icon: "at", title: full(a.name), end: toggle(full(a.name), a.on, (on) => turn(a.name, on)) }))),
    block("New address", el("div", { className: "card" }, makeForm())),
  ];
} });

export const screens = { mailSettings };

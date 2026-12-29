// Passwords' own settings page, opened from its screen (docs/design/passwords.md;
// David's feedback on 0.14: Passwords is no tab of Settings): how long it stays
// open, website icons, the fingerprint, the Bitwarden apps (the server's address,
// sign-ins waiting, apps signed in, the stores trusting this device), import and
// export, closing, turning it off here; and the PIN step and the code a Bitwarden
// app's sign-in asks for, wherever the window is (this file is loaded with the app)
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/codebox.js";
import "../../kit/pin.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { invoke, fail, toast, take, go, isOpen } from "../../app.js";
import * as device from "../../here.js";
import { settleEdits } from "./passwords.js";
import { notHere } from "./views.js";
import { lockCard } from "../signin/signin.js";

const ask = (action) => invoke("passwords", { action });

// a title over what it holds: rows, or a card of its own (a form, a word)
const section = (title, ...body) => el("section", { className: "sect" }, el("h2", { text: title }), ...body);
const rows = (...children) => el("div", { className: "card rows" }, ...children);
const card = (...children) => el("div", { className: "card pw-in" }, ...children);

// the Bitwarden apps' server, and Commonty's certificate put into this computer's browsers: said first
// and done only on a yes. Set up already, there is nothing to ask, and nothing is made anew: a new
// address would sign the apps out
export async function setUpApps(then) {
  const s = await ask({ do: "status" });
  if (s.setUp) return then(s);
  const run = async () => then(await ask({ do: "setUp" }));
  // not on this system: its own words say so, and nothing is done
  if (!s.supported) return run();
  confirmPopup({ title: "Set up the Bitwarden apps?", yes: "Set up", danger: false, safe: true, // Enter held down is no yes
    text: "Commonty will run a small server that only this computer can reach, and add its own certificate to the browsers here, such as Chrome and Firefox, so that they accept it. The certificate is good for this computer's own address and nothing else. You can remove both in Passwords settings.",
    onyes: () => run().catch((e) => { fail(e); throw e; }) });
}

// entries that could not be saved before Passwords is turned off: it stays on unless the person says otherwise
function wouldLose(n, lose) {
  const many = n === 1 ? "1 entry" : `${n} entries`;
  const box = popup({ title: `${many} not saved yet`, body: el("p", { text: `Turning Passwords off now would lose ${n === 1 ? "it" : "them"}. Open Passwords to save ${n === 1 ? "it" : "them"} first.` }),
    foot: el("div", { className: "pw-ask" },
      el("c-button", { label: "Cancel", variant: "secondary", onclick: () => box.close() }),
      el("c-button", { label: `Turn off and lose ${many}`, variant: "danger", onclick: () => { box.close(); lose(); } }),
      el("c-button", { label: "Open Passwords", autofocus: true, onclick: () => { box.close(); go("passwords"); } })) });
}

const trustWords = (t) => ({
  trusted: "Trusted",
  notTrusted: "Not yet",
  busy: t.why,
  unavailable: t.why,
})[t.state] ?? t.state;

const STAY = [[60, "1 hour"], [15, "15 minutes"], [240, "4 hours"], [0, "Until Commonty locks"]];

// a lock card's way out: its Cancel, and Esc
// this device's keys for the Bitwarden apps were made anew at an unlock: every entry is there, and what
// was kept under the old ones is said. It stays until it is read
export function sayRenewed(s) {
  if (!s?.renewed) return;
  const { unfinished: n, made } = s.renewed;
  const lost = sealedHere(s.renewed) ? ` ${upper(sealedHere(s.renewed))} on this device ${n === 1 && !made ? "is" : "are"} gone.` : "";
  toast(`Your passwords were opened anew on this device. Sign in again in the Bitwarden apps here.${lost}`, { ms: 30000 });
}
const upper = (words) => words[0].toUpperCase() + words.slice(1);
// what is on this device alone, in words: `unfinished` is null where they could not be counted
const sealedHere = ({ unfinished: n, made }) => [n === 0 ? null : n === 1 ? "one unfinished entry" : n ? `${n} unfinished entries` : "your unfinished entries", made ? "the passwords you made lately" : null].filter(Boolean).join(" and ");

// The PIN step in the card over the page. Where what is kept on this device opens only with the PIN
// the person had before, or not at all, the card asks about it before any of it goes
export async function openWith(veil, cancel, action, done) {
  const s = await ask(action);
  if (!s?.asks) { veil.remove(); return done(s); }
  if (!veil.isConnected) return;
  const { earlier } = s.asks, what = sealedHere(s.asks);
  const without = () => openWith(veil, cancel, { ...action, earlier: undefined, without: true }, done);
  const leave = el("c-button", { label: "Open without them", variant: "secondary", full: true, onclick: () => without().catch(fail) });
  veil.replaceChildren(lockCard({
    id: "passwords-earlier-pin",
    icon: "padlock",
    state: "Passwords",
    label: earlier ? "The PIN before" : null,
    about: earlier ? `Enter the PIN you had before to keep ${what} on this device.` : `${upper(what)} on this device cannot be opened any more. Every saved entry is still there.`,
    action: earlier ? "Keep them" : "Open without them",
    below: earlier ? [leave, cancel] : [cancel],
    unlock: earlier ? (pin) => openWith(veil, cancel, { ...action, earlier: pin }, done) : without,
  }));
  // an Enter still held from the PIN lets nothing go
  (earlier ? veil.querySelector("c-pin") : cancel)?.focus?.();
}
export const lockCancel = (onclick) => el("c-button", { label: "Cancel", variant: "secondary", full: true, onclick });
export function escCancels(veil, cancel) {
  const esc = (e) => {
    if (veil.isConnected && e.key !== "Escape") return;
    document.removeEventListener("keydown", esc, true); // (taken away by a lock: Esc is not its any more)
    if (veil.isConnected) cancel.button.click();
  };
  document.addEventListener("keydown", esc, true);
}

// a Bitwarden app asks to sign in: the PIN step, as Commonty's own lock
// card over the page (David's design, 2026-12-20); Cancel refuses it
function pinStep({ id, app }) {
  document.querySelector(".locked.over")?.remove();
  let veil;
  const cancel = lockCancel(async () => {
    veil.remove();
    try { await ask({ do: "refuse", id }); } catch (e) { fail(e); }
  });
  veil = el("div", { className: "locked over", role: "dialog", ariaLabel: `Unlock Passwords for Bitwarden ${app}` }, lockCard({
    id: "passwords-pin",
    icon: "padlock",
    state: `Passwords · Bitwarden ${app}`,
    below: [cancel],
    unlock: (pin) => openWith(veil, cancel, { do: "approve", id, pin }, (s) => {
      sayRenewed(s);
      toast(`Bitwarden ${app} signed in`);
    }),
  }));
  if (!isOpen()) return;
  escCancels(veil, cancel);
  document.body.append(veil);
  veil.querySelector("c-pin, c-button")?.focus?.();
}

window.addEventListener("commonty-passwords-ask", (e) => pinStep(e.detail));
window.addEventListener("commonty-passwords-code", (e) => {
  popup({ title: "Bitwarden verification code", body: el("c-codebox", { value: e.detail.code }) });
});

const PAGES = { main: "Passwords settings", apps: "Bitwarden apps", import: "Import and export", emergency: "Emergency access" };

export const passwordsSettings = {
  frame: "app",
  service: "Passwords",
  sub: true,
  render(p = {}) {
    const body = el("c-sections", { className: "tab pw-set" });
    let page = ["apps", "import", "emergency"].includes(p.page) ? p.page : "main";
    let last = null;
    let emergency = null;
    const act = async (action, done) => {
      try { draw(await ask(action)); if (done) toast(done); }
      catch (e) { fail(e); }
    };
    // a page opened from the first one goes back to it, the first one to Passwords
    const root = el("c-settings", { dataset: { app: "passwords" }, body, onback: () => {
      if (page === "main") { go("passwords"); return; }
      page = "main";
      if (last) draw(last); else read();
    } });
    const head = () => {
      const label = PAGES[page];
      Object.assign(root, { label, back: page === "main" ? "Passwords" : PAGES.main, sections: [{ key: page, label }], active: page });
    };
    const main = (s) => {
      // an old link, or a device where Passwords was never opened: nothing to set here yet
      if (!s.on) {
        const start = el("c-row", { icon: "padlock", title: "Not set up on this device", action: "Set up" });
        start.onaction = () => go("passwords");
        return [section("Passwords", rows(start))];
      }
      const list = [];
      const stay = el("c-select", { label: "Stay open after unlock", bare: true, size: "small", options: STAY.map(([m, words]) => ({ value: String(m), label: words })), value: String(s.minutes) });
      stay.addEventListener("change", async () => {
        try { await invoke("set_setting", { name: "passwordsMinutes", value: Number(stay.value) }); toast("Saved"); }
        catch (e) { fail(e); }
      });
      list.push(el("c-row", { icon: "clock", title: "Stay open after unlock", end: stay }));
      const icons = el("c-toggle", { label: "Website icons", checked: s.icons !== false });
      icons.addEventListener("change", async (e) => {
        const on = e.detail;
        try { await invoke("set_setting", { name: "passwordsIcons", value: on }); toast("Saved"); }
        catch (err) { icons.checked = !on; fail(err); }
      });
      list.push(el("c-row", { icon: "globe", title: "Website icons", end: icons }));
      const leaks = el("c-toggle", { label: "Look for leaked passwords", checked: Boolean(s.leaks) });
      leaks.addEventListener("change", async (e) => {
        const on = e.detail;
        try { await invoke("set_setting", { name: "passwordsLeaks", value: on }); toast("Saved"); }
        catch (err) { leaks.checked = !on; fail(err); }
      });
      list.push(el("c-row", { icon: "warn", title: "Look for leaked passwords", meta: "Asks haveibeenpwned.com with 5 characters of each password's hash, never the password", end: leaks }));
      if (s.fingerprintAvailable || s.fingerprint) {
        const fp = el("c-toggle", { label: "Fingerprint, then PIN", checked: s.fingerprint });
        fp.addEventListener("change", async (e) => {
          const on = e.detail;
          try { await ask({ do: "fingerprint", on }); toast("Saved"); }
          catch (err) { fp.checked = !on; fail(err); }
        });
        list.push(el("c-row", { icon: "padlock", title: "Fingerprint, then PIN", end: fp }));
      }
      // the Bitwarden apps are apart from keeping passwords: set up only by those who want them
      if (s.supported && !s.setUp) {
        const setUp = el("c-row", { icon: "laptop", title: "Bitwarden apps", action: "Set up" });
        setUp.onaction = () => setUpApps(draw).catch(fail);
        list.push(setUp);
      } else if (s.setUp) {
        const n = s.signedIn.length;
        const apps = el("c-row", { icon: "laptop", title: "Bitwarden apps", meta: s.running ? (n ? `${n} signed in` : "None signed in") : s.problem ?? "Stopped", action: "Open" });
        apps.onaction = () => { page = "apps"; draw(last); };
        list.push(apps);
      }
      const imp = el("c-row", { icon: "upload", title: "Import and export", action: "Open" });
      imp.onaction = () => { page = "import"; draw(last); };
      list.push(imp);
      const em = el("c-row", { icon: "person", title: "Emergency access", action: "Open" });
      em.onaction = async () => { try { emergency = await ask({ do: "emergency" }); page = "emergency"; draw(last); } catch (e) { fail(e); } };
      list.push(em);
      const parts = [section("General", rows(...list))];
      // the entries and the files attached to them, opened here or not
      const here = [el("c-row", { icon: "laptop", title: "All entries and their files", end: device.button([{ app: "passwords", id: "all", title: "Passwords" }]) })];
      if (s.open) {
        const close = el("c-row", { icon: "padlock", title: "Close now", action: "Close" });
        close.onaction = async () => { if (await settleEdits()) act({ do: "close" }, "Closed"); };
        here.push(close);
      }
      // the setting goes off and nothing runs here; the passwords stay in the account
      const off = el("c-row", { icon: "trash", title: "Turn off on this device", action: "Turn off", danger: true, confirm: "Turn Passwords off here? Your passwords stay in your account." });
      off.onaction = async () => {
        // what is being typed is asked about first; other unfinished entries the app saves by itself
        if (!(await settleEdits())) return;
        const turn = async (lose) => {
          try {
            const { unsaved } = await ask({ do: "turn", on: false, ...(lose && { lose }) });
            if (unsaved) return wouldLose(unsaved, () => turn(unsaved));
            toast("Turned off"); go("home");
          } catch (e) { fail(e); }
        };
        await turn();
      };
      here.push(off);
      parts.push(section("This device", rows(...here)));
      return parts;
    };
    // Bitwarden apps: the address, sign-ins waiting, the apps signed in, the stores that trust this device
    const apps = (s) => {
      const parts = [section("Server address for this device", card(el("c-codebox", { value: s.address }),
        el("p", { className: "meta", text: "In the Bitwarden app: Self-hosted → paste → Log in with SSO." })))];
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
      parts.push(section("Signed in", signed.length ? rows(...signed) : card(el("c-empty", { quiet: true, title: "None" }))));
      const stores = s.stores.map((st) => el("c-row", { icon: st.trust.state === "trusted" ? "check" : "warn", title: st.name, meta: trustWords(st.trust) }));
      const cli = el("c-row", { icon: "terminal", title: "Bitwarden command line", meta: "NODE_EXTRA_CA_CERTS", action: "Save certificate" });
      cli.onaction = async () => {
        try { const r = await ask({ do: "authorityFile" }); toast(`Saved ${r.file}`); }
        catch (e) { fail(e); }
      };
      const all = rows(...stores, cli), trust = el("c-button", { label: "Trust", variant: "secondary", size: "small", onclick: () => act({ do: "trust" }) });
      parts.push(s.stores.some((st) => st.trust.state !== "trusted")
        ? el("section", { className: "sect" }, el("div", { className: "sect-head" }, el("h2", { text: "Trusted by" }), trust), all) : section("Trusted by", all));
      const remove = el("c-row", { icon: "trash", title: "Remove from this device", action: "Remove", danger: true, confirm: "Remove the Bitwarden apps' server and certificate from this device?" });
      remove.onaction = async () => { page = "main"; await act({ do: "remove" }, "Removed"); };
      parts.push(section("This device", rows(remove)));
      return parts;
    };
    // Import and export (passwords.md, Import): the file is read here, shown as what
    // it would add, and written only on the member's go-ahead
    const base64 = (buf) => {
      const b = new Uint8Array(buf);
      let out = "";
      for (let i = 0; i < b.length; i += 0x8000) out += String.fromCharCode(...b.subarray(i, i + 0x8000));
      return btoa(out);
    };
    const importPage = (s) => {
      if (!s.open) {
        const unlock = el("c-row", { icon: "padlock", title: "Passwords is closed", action: "Unlock" });
        unlock.onaction = () => go("passwords");
        return [section("Import and export", rows(unlock))];
      }
      const file = el("input", { type: "file", id: "import-file", accept: ".csv,.json,.zip,.1pux,.kdbx,.txt", hidden: true, onchange: () => { chosen.textContent = file.files?.[0]?.name ?? ""; } });
      const chosen = el("span", { className: "pw-chosen" });
      const choose = el("div", { className: "pw-buttons" }, el("c-button", { label: "Choose a file", variant: "secondary", onclick: () => file.click() }), chosen, file);
      const pass = el("c-field", { id: "import-password", label: "Password of the file (KeePass or a protected export)", type: "password" });
      const into = el("c-field", { id: "import-folder", label: "Put everything in this folder (optional)", placeholder: "From Chrome" });
      const result = el("div", { className: "import-result" });
      const columns = el("div", { className: "import-columns", hidden: true });
      let bytes = null;
      const run = async (mapping) => {
        result.replaceChildren();
        const f = file.files?.[0];
        if (!f) { fail("Choose a file first"); return; }
        bytes = base64(await f.arrayBuffer());
        try {
          show(await ask({ do: "importPreview", file: bytes, password: take("import-password") || null, mapping: mapping ?? null }));
        } catch (e) {
          if (String(e).includes("choose the columns") && /\.(csv|txt)$/i.test(f.name)) chooseColumns(await f.text());
          else fail(e);
        }
      };
      const chooseColumns = (text) => {
        const header = text.split(/\r?\n/, 1)[0].split(",").map((h) => h.replace(/^"|"$/g, ""));
        const kinds = [["name", "Name"], ["url", "Website"], ["username", "Username"], ["password", "Password"], ["notes", "Notes"], ["totp", "One-time code"], ["folder", "Folder"]];
        const picks = kinds.map(([k, label]) => {
          const sel = el("c-select", { label, options: [{ value: "", label: "—" }, ...header.map((h, i) => ({ value: String(i), label: h || `Column ${i + 1}` }))], value: "" });
          return [k, sel];
        });
        columns.hidden = false;
        columns.replaceChildren(el("p", { className: "meta", text: "No column looked like a password. Say which is which:" }), ...picks.map((p) => p[1]),
          el("c-button", { label: "Show what would be added", onclick: () => {
            const mapping = {};
            for (const [k, sel] of picks) if (sel.value !== "") mapping[k] = Number(sel.value);
            run(mapping);
          } }));
      };
      const some = (n, one, many) => n ? `${n} ${n === 1 ? one : many}` : null;
      const show = (p) => {
        const wrong = el("div");
        columns.hidden = true;
        const bits = [`${p.count} to add`, p.duplicates ? `${p.duplicates} already here` : null, some(p.logins, "login", "logins"), some(p.notes, "note", "notes"), some(p.cards, "card", "cards"), some(p.identities, "identity", "identities"), some(p.passkeys, "passkey", "passkeys"), some(p.files, "attachment", "attachments")].filter(Boolean);
        const parts = [el("c-row", { icon: "check", title: p.format, meta: bits.join(" · ") })];
        if (p.names.length) parts.push(el("p", { className: "meta", text: p.names.join(", ") + (p.count > p.names.length ? ", …" : "") }));
        if (p.folders.length) parts.push(el("p", { className: "meta", text: `Folders: ${p.folders.join(", ")}` }));
        parts.push(left(p.skippedCount, "could not be read", p.skipped));
        parts.push(el("c-button", { label: p.count ? `Add ${some(p.count, "item", "items")}` : "Nothing to add", disabled: !p.count, onclick: async (e) => {
          const button = e.currentTarget;
          wrong.replaceChildren();
          button.disabled = true;
          try {
            const r = await ask({ do: "importRun", token: p.token, into: into.value || null });
            result.replaceChildren(el("c-row", { icon: "check", title: `Added ${some(r.added, "item", "items") ?? "nothing"}`, meta: some(r.files, "attachment", "attachments") ?? "" }), left(r.failedCount, "could not be added", r.failed));
            toast(`Added ${some(r.added, "item", "items") ?? "nothing"}`);
          } catch (e) {
            // stays there until it is pressed again or the page is left: nothing was added, and it can be tried again
            wrong.replaceChildren(el("c-notice", { failure: e }));
            button.disabled = false;
          }
        } }), wrong);
        result.replaceChildren(...parts);
      };
      // what does not come in, each with why
      const left = (n, what, list) => n ? el("details", {}, el("summary", { text: `${n} ${what}` }), el("ul", {}, ...(list ?? []).map((t) => el("li", { text: t })))) : "";
      const exportPass = el("c-field", { id: "export-password", label: "Protect the file with a password (8 or more characters, optional)", type: "password" });
      // asked where it goes in the system's dialog, and written there by the app
      const saved = async (action) => {
        try {
          const r = await ask(action);
          if (!r.saved) return;
          exportPass.value = "";
          const away = notHere((await ask({ do: "items" }).catch(() => null /* it is saved: only this word about it is missing */))?.away, (at) => new Date(at).toLocaleDateString());
          toast(`Saved ${r.name}${away ? `. It does not hold what is missing here. ${away}` : ""}`, away ? { ms: 30000 } : {});
        } catch (e) { fail(e); }
      };
      const save = () => saved({ do: "export", password: exportPass.value || null });
      const saveZip = () => saved({ do: "exportZip" });
      return [
        section("Import", card(choose, pass, into, el("c-button", { label: "Show what would be added", onclick: () => run(null) }), columns, result,
          el("p", { className: "meta", text: "Nothing is written until you say so. Items already here are skipped. Files up to 50 MB." }))),
        section("Export", card(exportPass, el("div", { className: "pw-buttons" }, el("c-button", { label: "Export as JSON", variant: "secondary", onclick: save }), el("c-button", { label: "Export with attachments (zip)", variant: "secondary", onclick: saveZip })),
          el("p", { className: "meta", text: "Bitwarden's format. Without a password, and always in the zip, the file holds your passwords in the clear: keep it somewhere safe and delete it after." })))];
    };
    // Emergency access: who may get in and after how long, the requests to refuse
    const emergencyPage = () => {
      if (!emergency.available) return [section("Emergency access", card(el("c-empty", { quiet: true, title: "Needs the boxes and Commonty's account service, which this device does not reach yet" })))];
      const again = async (done) => { try { emergency = await ask({ do: "emergency" }); draw(last); if (done) toast(done); } catch (e) { fail(e); } };
      const parts = [];
      if (emergency.requests.length) {
        parts.push(section("Asking to get in", rows(...emergency.requests.map((q) => {
          const r = el("c-row", { icon: "warn", title: `${q.grantee} asked for access`, meta: new Date(q.at).toLocaleString(), action: "Refuse", danger: true });
          r.onaction = async () => { try { await ask({ do: "emergencyRefuse", id: q.grant }); await again("Refused"); } catch (e) { fail(e); } };
          return r;
        }))));
      }
      const days = (g) => `${g.waitDays} day${g.waitDays > 1 ? "s" : ""}`;
      parts.push(section("May get in", emergency.grants.length ? rows(...emergency.grants.map((g) => {
        const r = el("c-row", { icon: "person", title: g.grantee, meta: `After a wait of ${days(g)}`, action: "End", danger: true, confirm: `End ${g.grantee}'s access? What they were given stops working.` });
        r.onaction = async () => { try { await ask({ do: "emergencyEnd", id: g.id }); await again("Ended"); } catch (e) { fail(e); } };
        return r;
      })) : card(el("c-empty", { quiet: true, title: "Nobody" }))));
      const who = el("c-field", { id: "emergency-who", label: "Their username" });
      const wait = el("c-select", { label: "Wait", options: [1, 3, 7, 14, 30, 90].map((d) => ({ value: String(d), label: `${d} day${d > 1 ? "s" : ""}` })), value: String(emergency.defaultWait) });
      parts.push(section("Give access", card(who, wait,
        el("c-button", { label: "Give access", onclick: async () => {
          if (!who.value.trim()) { fail("Say who"); return; }
          try { await ask({ do: "emergencyGrant", grantee: who.value.trim(), waitDays: Number(wait.value) }); await again("Access given, after the wait"); } catch (e) { fail(e); }
        } }))));
      return parts;
    };
    const draw = (s) => {
      last = s;
      if (page === "apps" && !s.setUp && s.supported) page = "main";
      if (page === "emergency" && !emergency) page = "main";
      head();
      body.replaceChildren(...(page === "apps" ? apps(s) : page === "import" ? importPage(s) : page === "emergency" ? emergencyPage() : main(s)));
    };
    // its name and the way back are there from the start, whatever comes of it
    const start = (...more) => { head(); body.replaceChildren(...more); };
    const read = () => {
      start();
      ask({ do: "status" }).then(async (s) => { if (page === "emergency" && s.on) emergency = await ask({ do: "emergency" }); draw(s); }).catch((e) => start(el("c-empty", { failure: e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: read }) })));
    };
    read();
    return root;
  },
  // a phone's arrow is the header's
  back() { document.querySelector("c-settings[data-app=passwords]")?.leave(); return true; },
};

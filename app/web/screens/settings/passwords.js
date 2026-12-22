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
import { invoke, fail, toast, take, refresh } from "../../app.js";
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
    toggle.addEventListener("change", async (e) => {
      await act({ do: "turn", on: e.detail });
      // the page's copy of the setting (Home's tile follows it) is read again at once, on or off
      await refresh().catch(fail);
    });
    const list = [el("c-row", { icon: "password", title: "Passwords on this device", end: toggle })];
    if (s.on) {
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
      if (s.fingerprintAvailable || s.fingerprint) {
        const fp = el("c-toggle", { label: "Unlock with fingerprint, then PIN", checked: s.fingerprint });
        fp.addEventListener("change", async (e) => {
          const on = e.detail;
          try { await ask({ do: "fingerprint", on }); toast("Saved"); }
          catch (err) { fp.checked = !on; fail(err); }
        });
        list.push(el("c-row", { icon: "key", title: "Unlock with fingerprint", meta: "Your fingerprint first, then your PIN as ever", end: fp }));
      }
      // the Bitwarden apps are apart from keeping passwords: set up only by those who want them
      if (s.supported && !s.setUp) {
        const setUp = el("c-row", { icon: "laptop", title: "Bitwarden apps", meta: "Fill in passwords in Bitwarden's apps and browser extensions", action: "Set up" });
        setUp.onaction = () => act({ do: "setUp" }, "Set up");
        list.push(setUp);
      } else if (s.setUp) {
        const n = s.signedIn.length;
        const apps = el("c-row", { icon: "laptop", title: "Bitwarden apps", meta: s.running ? (n ? `${n} signed in` : "None signed in") : s.problem ?? "Stopped", action: "Open" });
        apps.onaction = () => { page = "apps"; draw(last); };
        list.push(apps);
      }
      const imp = el("c-row", { icon: "upload", title: "Import and export", meta: "From Chrome, Firefox, Bitwarden, 1Password, KeePass and others", action: "Open" });
      imp.onaction = () => { page = "import"; draw(last); };
      list.push(imp);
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
  // Import and export (passwords.md, Import): the file is read here, shown as what
  // it would add, and written only on the member's go-ahead
  const base64 = (buf) => {
    const b = new Uint8Array(buf);
    let out = "";
    for (let i = 0; i < b.length; i += 0x8000) out += String.fromCharCode(...b.subarray(i, i + 0x8000));
    return btoa(out);
  };
  const importPage = (s) => {
    const back = el("button", { type: "button", className: "back-link", onclick: () => { page = "main"; draw(last); } }, icon("back"), "Passwords");
    if (!s.open) {
      return [back, section("Import and export", el("div", { className: "empty", text: "Open Passwords first: its page asks for your PIN." }))];
    }
    const file = el("input", { type: "file", id: "import-file", accept: ".csv,.json,.zip,.1pux,.kdbx,.txt" });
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
        const sel = el("select", { ariaLabel: label }, el("option", { value: "", text: "—" }), ...header.map((h, i) => el("option", { value: String(i), text: h || `Column ${i + 1}` })));
        return [k, sel, el("label", { className: "pick" }, el("span", { text: label }), sel)];
      });
      columns.hidden = false;
      columns.replaceChildren(el("p", { className: "meta", text: "No column looked like a password. Say which is which:" }), ...picks.map((p) => p[2]),
        el("c-button", { label: "Show what would be added", onclick: () => {
          const mapping = {};
          for (const [k, sel] of picks) if (sel.value !== "") mapping[k] = Number(sel.value);
          run(mapping);
        } }));
    };
    const show = (p) => {
      columns.hidden = true;
      const bits = [`${p.count} to add`, p.duplicates ? `${p.duplicates} already here` : null, p.logins ? `${p.logins} logins` : null, p.notes ? `${p.notes} notes` : null, p.cards ? `${p.cards} cards` : null, p.identities ? `${p.identities} identities` : null, p.passkeys ? `${p.passkeys} passkeys` : null, p.files ? `${p.files} attachments` : null].filter(Boolean);
      const parts = [el("c-row", { icon: "check", title: p.format, meta: bits.join(" · ") })];
      if (p.names.length) parts.push(el("p", { className: "meta", text: p.names.join(", ") + (p.count > p.names.length ? ", …" : "") }));
      if (p.folders.length) parts.push(el("p", { className: "meta", text: `Folders: ${p.folders.join(", ")}` }));
      if (p.skippedCount) parts.push(el("details", {}, el("summary", { text: `${p.skippedCount} could not be read` }), el("ul", {}, ...p.skipped.map((t) => el("li", { text: t })))));
      parts.push(el("c-button", { label: p.count ? `Add ${p.count} items` : "Nothing to add", disabled: !p.count, onclick: async () => {
        try {
          const r = await ask({ do: "importRun", token: p.token, into: into.value || null });
          result.replaceChildren(el("c-row", { icon: "check", title: `Added ${r.added} items`, meta: r.failedCount ? `${r.failedCount} could not be added` : r.files ? `${r.files} attachments` : "" }));
          toast(`Added ${r.added} items`);
        } catch (e) { fail(e); }
      } }));
      result.replaceChildren(...parts);
    };
    const exportPass = el("c-field", { id: "export-password", label: "Protect the file with a password (8 or more characters, optional)", type: "password" });
    const download = (r) => {
      const url = URL.createObjectURL(new Blob([r.text], { type: "application/json" }));
      const a = el("a", { href: url, download: "commonty-passwords.json" });
      document.body.append(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 10000);
    };
    const save = async () => {
      try { await ask({ do: "export", password: take("export-password") || null }).then(download); }
      catch (e) { fail(e); }
    };
    const saveZip = async () => {
      try {
        await ask({ do: "exportZip" }).then((r) => {
          const bin = Uint8Array.from(atob(r.zip), (c) => c.charCodeAt(0));
          const url = URL.createObjectURL(new Blob([bin], { type: "application/zip" }));
          const a = el("a", { href: url, download: "commonty-passwords.zip" });
          document.body.append(a);
          a.click();
          a.remove();
          setTimeout(() => URL.revokeObjectURL(url), 10000);
        });
      } catch (e) { fail(e); }
    };
    return [back,
      section("Import", el("div", { className: "rows-form" }, file, pass, into, el("c-button", { label: "Show what would be added", onclick: () => run(null) }), columns, result),
        el("p", { className: "meta", text: "Nothing is written until you say so. Items already here are skipped. Files up to 50 MB." })),
      section("Export", el("div", { className: "rows-form" }, exportPass, el("c-button", { label: "Export as JSON", variant: "secondary", onclick: save }), el("c-button", { label: "Export with attachments (zip)", variant: "secondary", onclick: saveZip })),
        el("p", { className: "meta", text: "Bitwarden's format. Without a password, and always in the zip, the file holds your passwords in the clear: keep it somewhere safe and delete it after." }))];
  };
  const draw = (s) => {
    last = s;
    if (page === "apps" && !(s.on && s.setUp)) page = "main";
    if (page === "import" && !s.on) page = "main";
    body.replaceChildren(...(page === "apps" ? apps(s) : page === "import" ? importPage(s) : main(s)));
  };
  ask({ do: "status" }).then(draw).catch((e) => {
    body.replaceChildren(el("div", { className: "empty", text: "Passwords could not be read" }));
    fail(e);
  });
  return body;
}

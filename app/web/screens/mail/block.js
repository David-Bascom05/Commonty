// Blocking a sender: a filter that puts what comes from exactly that address
// into the Trash. It stands with the other filters in Mail's settings.
"use strict";

import { status, invoke, fail, toast } from "../../app.js";

const ask = (action) => invoke("mail", { action });

// that, and nothing else beside it
const blocks = (r, address) => r.trash && r.from?.toLowerCase() === address && !r.to && !r.subject && !r.words && !r.file;

async function set(address, on, ids = []) {
  try {
    const done = on ? [(await ask({ do: "ruleSave", id: null, rule: { from: address, to: null, subject: null, words: null, file: false, folder: null, label: null, archive: false, read: false, notSpam: false, trash: true } })).id] : [];
    for (const id of ids) await ask({ do: "ruleRemove", id });
    toast(on ? `${address} is blocked: its mail goes to Trash` : `${address} is no longer blocked`, "", () => set(address, !on, done));
  } catch (e) { fail(e); }
}

// what a message's menu offers about its sender; nothing where no address is
// known, and nothing on one's own mail
export async function blocking(e) {
  // a member is listed without an address: the whole one is no one else's
  const known = e.member || e.label === "removed" ? `${e.from}@${status.mailDomain}` : e.fromAddress;
  const address = e.sent ? "" : (known ?? "").toLowerCase();
  if (!address.includes("@")) return [];
  const ids = (await ask({ do: "rules" })).filter((r) => blocks(r, address)).map((r) => r.id);
  return [{ label: ids.length ? "Unblock sender" : "Block sender", icon: "blocked", onpick: () => set(address, !ids.length, ids) }];
}

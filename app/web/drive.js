// The Files drive's notes (docs/design/files-drive.md; the app's
// drive_notes.rs): read once, then again whenever the app says they changed
// (`commonty-drive`). A program's mass deletion is asked about in a banner
// under the header on every screen; a file that could not open offline is
// said in a toast. Files and the locked screen draw the rest
"use strict";

import { el, icon } from "./kit/dom.js";
import { invoke, toast, fail } from "./app.js";

let notes = null;
const watchers = new Set();

export function driveNotes() { return notes; }
export function onDriveNotes(fn) { watchers.add(fn); return () => watchers.delete(fn); }

export async function answer(what, extra = {}) {
  try { take(await invoke("drive", { action: { do: "answer", answer: what, ...extra } })); }
  catch (e) { fail(e); }
}

const count = (n) => n.toLocaleString();

function take(n) {
  notes = n;
  banner();
  if (n?.offline?.length) {
    toast(n.offline.length === 1 ? `${n.offline[0]} needs the boxes` : `${n.offline.length} files need the boxes`, "error");
    answer("dismissOffline");
    return;
  }
  for (const f of watchers) f(n);
}

export async function readNotes() {
  try { take(await invoke("drive", { action: { do: "notes" } })); }
  catch { /* the app's drive is not there yet */ }
}

// the mass deletion held: Put them back, or Delete them, asked again in place
let asking = false;
function banner() {
  const b = document.getElementById("drive-banner");
  if (!b) return;
  const m = notes?.mass;
  const appScreen = document.body.classList.contains("frame-app");
  b.hidden = !m || !appScreen;
  if (b.hidden) { asking = false; return; }
  const btn = (label, variant, fn) => {
    const x = el("c-button", { label, variant, size: "tiny" });
    x.addEventListener("click", fn);
    return x;
  };
  if (asking) {
    b.replaceChildren(icon("warn"), el("span", { className: "ask", text: `Delete ${count(m.deleted)} files?` }),
      btn("Keep", "secondary", () => { asking = false; banner(); }),
      btn("Delete", "danger", async () => {
        asking = false;
        await answer("deleteThem");
        toast(`${count(m.deleted)} files deleted. Restorable from Trash.`);
      }));
    return;
  }
  b.replaceChildren(icon("warn"), el("span", { text: `A program deleted ${count(m.deleted)} files in Commonty.` }),
    m.changed ? el("c-badge", { text: `${count(m.changed)} changed`, tone: "red" }) : null,
    btn("Put them back", "primary", async () => { await answer("putBack"); toast(`${count(m.deleted)} files back`); }),
    btn("Delete them", "secondary", () => { asking = true; banner(); }));
}

// a screen change: the banner shows on the app's screens only
export function screenChanged() { banner(); }

window.addEventListener("commonty-drive", () => { readNotes(); });

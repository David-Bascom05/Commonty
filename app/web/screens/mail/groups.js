// The person's groups of people a mail goes to together: their list in Mail's
// settings and the window one is made in. To, Cc and Bcc offer them by name
// (people.js) and take their people.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { fail, invoke, toast } from "../../app.js";
import { namesIn, takesLists } from "./people.js";

const ask = (action) => invoke("mail", { action });

// `done()` once it is saved
function groupPopup(kept, done) {
  const name = el("c-field", { label: "Name", value: kept?.name ?? "", maxlength: 60, required: true });
  const people = el("c-field", { label: "People", line: "Usernames or addresses, with commas between", lines: 4, value: kept?.people.join(", ") ?? "", maxlength: 20000, required: true });
  const save = el("c-button", { label: "Save", onclick: () => form.requestSubmit() });
  const form = el("form", { className: "group-form", noValidate: true, onsubmit: async (e) => {
    e.preventDefault();
    if (!name.value.trim()) return name.focus();
    const who = namesIn(people.value);
    if (!who.length) return people.focus();
    save.busy = true;
    try { await ask({ do: "groupSave", id: kept?.id ?? null, name: name.value, people: who }); p.close(); done(); }
    catch (why) { fail(why); } finally { save.busy = false; }
  } }, name, people,
  // Enter in the name saves
  el("c-button", { type: "submit", label: "Save", hidden: true }));
  const p = popup({ title: kept ? "Group" : "New group", className: "small", body: form, foot: [el("c-button", { variant: "quiet", label: "Cancel", onclick: () => p.close() }), save] });
  takesLists(people.input);
  name.focus();
}

// in Mail's settings
export async function groupRows(again) {
  const rows = (await ask({ do: "groups" })).map((g) => {
    const remove = async () => {
      try {
        await ask({ do: "groupDelete", id: g.id });
        again();
        toast("Group deleted", "", async () => { try { await ask({ do: "groupSave", id: null, name: g.name, people: g.people }); } catch (e) { fail(e); } again(); });
      } catch (e) { fail(e); }
    };
    return el("c-row", { icon: "person", title: g.name, meta: g.people.join(", "), action: "Change", onaction: () => groupPopup(g, again), action2: "Delete", onaction2: remove });
  });
  return [...rows, el("c-row", { icon: "plus", title: rows.length ? "Another group" : "No groups yet", action: "New group", onaction: () => groupPopup(null, again) })];
}

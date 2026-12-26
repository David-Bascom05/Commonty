// The entries that are not logins: what a card, an identity and a note hold, in the Bitwarden apps' own
// names, for the form, the view and the list. Plain data and pure functions; nothing here touches the page
"use strict";
import { blank } from "./draft.js";

const month = (v) => v.replace(/\D/g, "").replace(/^0+/, "").slice(0, 2);
const year = (v) => { const d = v.replace(/\D/g, "").slice(0, 4); return d.length === 2 ? `20${d}` : d; };

const HOLDS = {
  3: ["card", [
    { key: "cardholderName", label: "Name on the card" },
    { key: "number", label: "Number", mono: true, secret: true },
    { key: "expMonth", label: "Expires, month", clean: month, placeholder: "MM", half: true },
    { key: "expYear", label: "Expires, year", clean: year, placeholder: "YYYY", half: true },
    { key: "code", label: "Security code", mono: true, secret: true },
  ]],
  4: ["identity", [
    { key: "title", label: "Title" }, { key: "firstName", label: "First name" }, { key: "middleName", label: "Middle name" }, { key: "lastName", label: "Last name" },
    { key: "company", label: "Company" }, { key: "email", label: "Email" }, { key: "phone", label: "Phone" },
    { key: "address1", label: "Address" }, { key: "address2", label: "Address, line 2" }, { key: "address3", label: "Address, line 3" },
    { key: "postalCode", label: "Postcode" }, { key: "city", label: "City" }, { key: "state", label: "Region" }, { key: "country", label: "Country" },
    { key: "username", label: "Username" },
    { key: "ssn", label: "National number", secret: true }, { key: "passportNumber", label: "Passport number", secret: true }, { key: "licenseNumber", label: "Licence number", secret: true },
  ]],
};

/** The kinds a new entry can be of, in the order they are offered */
export const KINDS = [[1, "Login"], [3, "Card"], [2, "Note"], [4, "Identity"]];

/** A new entry of the kind a section shows; a login anywhere else */
export const typeOf = (section) => ({ card: 3, note: 2, identity: 4 })[section] ?? 1;
export const fresh = (type) => type === 1 ? blank() : { type, name: "", notes: null, ...(HOLDS[type] ? { [HOLDS[type][0]]: {} } : { secureNote: { type: 0 } }) };

/** The entry as another kind: what both have stays (its name, its notes, its folder) */
export const asKind = (r, type) => ({ ...fresh(type), name: r.name, notes: r.notes ?? null, folderId: r.folderId ?? null });

/** What a form of this kind asks for: each with what it says now and how it is changed. An emptied one is null */
export function fields(r) {
  const [part, all] = HOLDS[r.type] ?? [], was = new Set(Object.keys(r[part] ?? {}));
  return (all ?? []).map((f) => ({ ...f, value: r[part]?.[f.key] ?? "", set: (v) => {
    const holds = (r[part] ??= {}), now = (f.clean ? f.clean(v) : v) || null;
    // one that was not there and is emptied again was not changed
    if (now === null && !was.has(f.key)) delete holds[f.key]; else holds[f.key] = now;
  } }));
}

/** What the view shows: only what is filled, a card's month and year as one */
export function filled(r) {
  const out = [];
  if (r.type === 3 && r.card?.brand) out.push({ label: "Brand", value: r.card.brand });
  for (const f of fields(r)) {
    if (f.key === "expYear" || (f.key !== "expMonth" && !f.value)) continue;
    if (f.key !== "expMonth") out.push({ label: f.label, value: String(f.value), secret: f.secret, mono: f.mono });
    else if (f.value || r.card.expYear) out.push({ label: "Expires", value: [f.value, r.card.expYear].filter(Boolean).join("/") });
  }
  return out;
}

/** The line under its name in the list: which card, whose identity */
export function under(r) {
  const n = r.type === 3 ? String(r.card?.number ?? "").replace(/\D/g, "") : "";
  if (n.length > 4) return [r.card.brand, `•••• ${n.slice(-4)}`].filter(Boolean).join(" ");
  if (r.type === 4) return [r.identity?.firstName, r.identity?.lastName].filter(Boolean).join(" ") || null;
  return null;
}

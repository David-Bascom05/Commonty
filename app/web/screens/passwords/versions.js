// Two versions of one entry, side by side (docs/design/passwords.md, Conflicts): what a person reads of each
// part that differs, and what is kept of both. Plain data and pure functions; nothing here touches the page
import { fields } from "./kinds.js";

const LABEL = { name: "Name", notes: "Notes", favorite: "Favourite", folderId: "Folder", reprompt: "Asks for the PIN", fields: "More fields", deletedDate: "In Trash",
  "login.username": "Username", "login.password": "Password", "login.totp": "One-time code", "login.uris": "Websites", "card.brand": "Brand" };
const SECRET = new Set(["login.password", "login.totp", "fields"]);
const at = (r, field) => field.split(".").reduce((v, k) => v?.[k], r);
const plain = (text) => text.replace(/([a-z])([A-Z])/g, "$1 $2").toLowerCase();

// one part's value in words; nothing there is said too
function words(field, v, folders) {
  if (field === "folderId") return folders.find((f) => f.id === v)?.name ?? "None";
  if (field === "deletedDate" || field === "favorite" || field === "reprompt") return v ? "Yes" : "No";
  if (field === "login.uris") return (v ?? []).map((u) => u.uri).filter(Boolean).join(", ") || "None";
  if (field === "fields") return (v ?? []).map((f) => `${f.name ?? ""}: ${f.value ?? ""}`).join(", ") || "None";
  return v === null || v === undefined || v === "" ? "Empty" : typeof v === "object" ? "Something else" : String(v);
}

/** Each part that differs: its label, what it is in the two, and whether it is a secret */
export function parts(c, folders = []) {
  const kind = new Map(fields(structuredClone(c.now)).map((f) => [f.key, f]));
  return c.differs.map((field) => {
    const own = kind.get(field.split(".")[1]);
    const last = plain(field.split(".").at(-1));
    return { field, label: LABEL[field] ?? own?.label ?? last[0].toUpperCase() + last.slice(1), secret: SECRET.has(field) || Boolean(own?.secret),
      now: words(field, at(c.now, field), folders), other: words(field, at(c.other, field), folders) };
  });
}

/** The passkeys and attachments of both, each with which version has it */
export function kept(c, theirs = "from the other one") {
  const has = (r, list, key, id) => (list(r) ?? []).some((x) => x[key] === id);
  const keys = (r) => r.login?.fido2Credentials, files = (r) => r.commontyAttachments;
  const where = (list, key, id) => { const a = has(c.now, list, key, id), b = has(c.other, list, key, id); return a && b ? "In both" : a ? "Only in the entry as it is now" : `Only ${theirs}`; };
  return {
    passkeys: (c.passkeys ?? []).map((k) => ({ id: k.credentialId, label: `Passkey · ${k.rpId ?? ""}`, line: [k.userName, where(keys, "credentialId", k.credentialId)].filter(Boolean).join(" · ") })),
    attachments: (c.attachments ?? []).map((a) => ({ id: a.id, label: a.fileName, line: where(files, "id", a.id) })),
  };
}

/** What starts chosen: this version's, and the other one's where this one has nothing. In Trash only where both are */
export const startsWith = (list) => new Set(list.filter((p) => p.field === "deletedDate" ? p.now === "Yes" : p.now === "Empty" || p.now === "None").map((p) => p.field));

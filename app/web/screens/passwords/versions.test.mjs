import test from "node:test";
import assert from "node:assert/strict";
import { parts, kept, startsWith } from "./versions.js";

const c = {
  differs: ["login.password", "login.username", "folderId", "deletedDate", "login.uris"],
  now: { type: 1, folderId: null, deletedDate: "2026-12-20", login: { username: "", password: "one", uris: [{ uri: "https://a.example" }], fido2Credentials: [{ credentialId: "k1" }] }, commontyAttachments: [{ id: "a" }] },
  other: { type: 1, folderId: "f", deletedDate: null, login: { username: "ana", password: "two", uris: [], fido2Credentials: [{ credentialId: "k1" }, { credentialId: "k2" }] }, commontyAttachments: [] },
  passkeys: [{ credentialId: "k1", rpId: "a.example" }, { credentialId: "k2", rpId: "a.example", userName: "ana" }],
  attachments: [{ id: "a", fileName: "key.txt" }],
};

test("each part that differs is said in words, a secret as one", () => {
  assert.deepEqual(parts(c, [{ id: "f", name: "Family" }]).map((p) => [p.label, p.now, p.other, p.secret]), [
    ["Password", "one", "two", true], ["Username", "Empty", "ana", false], ["Folder", "None", "Family", false], ["In Trash", "Yes", "No", false], ["Websites", "https://a.example", "None", false]]);
  const card = { differs: ["card.number", "card.cardholderName"], now: { type: 3, card: { number: "1", cardholderName: "A" } }, other: { type: 3, card: { number: "2" } } };
  assert.deepEqual(parts(card).map((p) => [p.label, p.secret, p.other]), [["Number", true, "2"], ["Name on the card", false, "Empty"]]);
});

test("what is empty here starts as the other's, and an entry is not in Trash unless both are", () => {
  assert.deepEqual([...startsWith(parts(c))], ["login.username", "folderId", "deletedDate"]);
});

test("passkeys and attachments of both say which version has them", () => {
  assert.deepEqual(kept(c, "from the phone"), { passkeys: [{ id: "k1", label: "Passkey · a.example", line: "In both" }, { id: "k2", label: "Passkey · a.example", line: "ana · Only from the phone" }],
    attachments: [{ id: "a", label: "key.txt", line: "Only in the entry as it is now" }] });
});

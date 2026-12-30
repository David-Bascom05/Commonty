// What a person chose for the extension, the only thing it ever stores
// (docs/design/extension.md, Settings): no login, no search, no address. A
// plain script: the worker and the popup both load it
{
/** What the extension offers by itself, each to be turned off */
const KINDS = ["login", "passkey", "new", "card", "address", "save", "paste"];
const known = (off) => KINDS.filter((k) => Array.isArray(off) && off.includes(k));
/** The settings as they are now; what was never chosen is off, and every kind offered */
const settings = async () => {
  const s = await chrome.storage.local.get({ signIn: false, notOn: [], notKinds: [] });
  return { signIn: s.signIn === true, notOn: Array.isArray(s.notOn) ? s.notOn : [], notKinds: known(s.notKinds) };
};
/** Signing in by itself after a fill, on or off */
const signIn = (on) => on ? chrome.storage.local.set({ signIn: true }) : chrome.storage.local.remove("signIn");
/** Nothing offered by itself on a site, by its name alone; `on` false: again */
const notOn = async (site, on) => {
  const now = (await settings()).notOn.filter((x) => x !== site);
  if (on) now.push(site);
  await (now.length ? chrome.storage.local.set({ notOn: now.sort() }) : chrome.storage.local.remove("notOn"));
};
/** One kind offered by itself or not; only those not offered are kept */
const offer = async (kind, on) => {
  const now = (await settings()).notKinds.filter((k) => k !== kind);
  const off = known(on ? now : [...now, kind]);
  await (off.length ? chrome.storage.local.set({ notKinds: off }) : chrome.storage.local.remove("notKinds"));
};
globalThis.chosen = { settings, signIn, notOn, offer };
}

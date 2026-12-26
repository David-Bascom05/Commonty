// What a person chose for the extension, the only thing it ever stores
// (docs/design/extension.md, Settings): no login, no search, no address. A
// plain script: the worker and the popup both load it
{
/** The settings as they are now; what was never chosen is off */
const settings = async () => {
  const s = await chrome.storage.local.get({ signIn: false, notOn: [] });
  return { signIn: s.signIn === true, notOn: Array.isArray(s.notOn) ? s.notOn : [] };
};
/** Signing in by itself after a fill, on or off */
const signIn = (on) => on ? chrome.storage.local.set({ signIn: true }) : chrome.storage.local.remove("signIn");
/** Nothing offered by itself on a site, by its name alone; `on` false: again */
const notOn = async (site, on) => {
  const now = (await settings()).notOn.filter((x) => x !== site);
  if (on) now.push(site);
  await (now.length ? chrome.storage.local.set({ notOn: now.sort() }) : chrome.storage.local.remove("notOn"));
};
globalThis.chosen = { settings, signIn, notOn };
}

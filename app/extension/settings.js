// What a person chose for the extension, the only thing it ever stores
// (docs/design/extension.md, Settings): no login, no search, no address. A
// plain script: the worker and the popup both load it
{
/** The settings as they are now; what was never chosen is off */
const settings = async () => {
  const s = await chrome.storage.local.get({ signIn: false });
  return { signIn: s.signIn === true };
};
/** Signing in by itself after a fill, on or off */
const signIn = (on) => on ? chrome.storage.local.set({ signIn: true }) : chrome.storage.local.remove("signIn");
globalThis.chosen = { settings, signIn };
}

// In a frame that has a login form: a password that a person pastes, told to
// the worker, which asks the app whether it is kept for another site. The page
// has it by then: this is a warning, not a lock. Nothing else pasted is read
if (!globalThis.commonty.pasted) {
  const { own, within } = globalThis.commonty;
  let last = null; // the field, and the word for this one paste
  addEventListener("paste", (e) => {
    const field = within(e.composedPath()[0]);
    if (!own || !e.isTrusted || field?.localName !== "input" || field.type !== "password") return;
    // as the field takes it: without the end of a line
    const text = (e.clipboardData?.getData("text/plain") ?? "").replace(/[\r\n]+/g, "");
    if (text.length < 8 || text.length > 1000) return;
    last = { field, n: [...crypto.getRandomValues(new Uint8Array(16))].join("-") };
    chrome.runtime.sendMessage({ do: "pasted", n: last.n, up: [...location.ancestorOrigins ?? []], text }).catch(() => {});
  }, true);
  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (from.id !== chrome.runtime.id || from.tab || m.do !== "unpaste") return;
    const it = m.n === last?.n && last.field.isConnected && !last.field.readOnly && !last.field.disabled;
    if (it) {
      last.field.value = "";
      for (const t of ["input", "change"]) last.field.dispatchEvent(new Event(t, { bubbles: true, composed: true }));
    }
    answer(Boolean(it));
  });
  globalThis.commonty.pasted = true;
}

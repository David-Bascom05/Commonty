// In a frame that has a login form: a login a person sends, told to the
// worker so that it can be offered for saving. What was typed is read here
// alone and only as it is sent, never while it is typed
if (!globalThis.commonty.sent) {
  const { find, read, own, active, byHand, within } = globalThis.commonty;
  let held = null; // pressed something: told once the form is really gone

  // the login typed in now: its user name and password; with a field, the one
  // that field is part of
  const typed = (field) => {
    const { fields, at } = read(document);
    let name = null;
    for (const g of find(fields)) {
      if (field && !Object.values(g.fields).flat().some((id) => at(id) === field)) continue;
      const of = (role) => at(g.fields[role]?.[0])?.value ?? "";
      const user = of("username") || of("email");
      const password = of("newPassword") || of("password");
      if (["login", "signup", "change"].includes(g.kind) && password) return { user, password, from: at((g.fields.newPassword ?? g.fields.password)[0]) };
      if (["name", "signup"].includes(g.kind) && user) name ??= { user, password: "" };
    }
    return name;
  };
  const tell = (t) => { held = null; chrome.runtime.sendMessage({ do: "sent", up: [...location.ancestorOrigins ?? []], user: t.user, password: t.password }).catch(() => {}); };

  // "Save this login", from a right-click: read now, sent or not
  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (from.id !== chrome.runtime.id || from.tab || m.do !== "save") return;
    const field = own && active();
    if (field) {
      const t = typed(field), f = byHand(field);
      const { user, password } = t?.password ? t : { user: f.username?.value ?? "", password: f.password?.value ?? "" };
      chrome.runtime.sendMessage({ do: "sent", up: [...location.ancestorOrigins ?? []], user, password, asked: true }).catch(() => {});
    }
    answer(Boolean(field));
  });

  // sent, by the form's own word, and with a person's press behind it
  addEventListener("submit", (e) => {
    if (!own || !e.isTrusted || !navigator.userActivation?.isActive) return;
    const t = typed();
    if (t) tell(t);
  }, true);

  // a page that sends without a form: a press, and then its password field
  // is gone. A press that only shows the password is not one
  const pressed = () => {
    const t = own && typed();
    if (!t) return;
    held = t;
    if (!t.password) return tell(t);
    const until = performance.now() + 8000;
    const look = () => {
      if (held !== t) return;
      if (!t.from.isConnected || !t.from.checkVisibility()) return tell(t);
      if (performance.now() < until) setTimeout(look, 250); else held = null;
    };
    setTimeout(look, 250);
  };
  const BUTTON = "button, [role=button], input[type=submit], input[type=button], input[type=image]";
  const button = (e) => e.composedPath().some((n) => n.matches?.(BUTTON)) || Boolean(within(e.composedPath()[0])?.closest?.(BUTTON));
  addEventListener("click", (e) => { if (e.isTrusted && button(e)) pressed(); }, true);
  addEventListener("keydown", (e) => { if (e.isTrusted && e.key === "Enter" && within(e.composedPath()[0])?.localName === "input") pressed(); }, true);
  addEventListener("pagehide", () => { if (held) tell(held); });
  globalThis.commonty.sent = true;
}

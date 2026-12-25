// What the menu and the popup both draw: the logins that fit, or why there
// are none to show, from the app's words alone
const COLOURS = ["#1D4470", "#1D5C42", "#8F3215", "#6B4510", "#2E6F8E", "#5B3E96", "#16304F"];
export const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids.filter(Boolean)); return e; };
const tile = (name) => {
  const s = el("span", { className: "tile", textContent: (name.trim()[0] ?? "?").toUpperCase(), ariaHidden: "true" });
  s.style.backgroundColor = COLOURS[[...name].reduce((n, c) => (n * 31 + c.codePointAt(0)) >>> 0, 0) % COLOURS.length];
  return s;
};

export const note = (words, press, go) => el("div", { className: "note" }, el("span", { textContent: words }), press && el("button", { className: "go", textContent: press, onclick: go }));

// why there is nothing to show: words, a button, what it sends
export const STATES = {
  locked: ["Commonty is locked", "Unlock", { do: "unlock" }],
  closed: ["Passwords is closed", "Open", { do: "open" }],
  away: ["The Commonty app is not running"],
};

/** The app's answer drawn into `at`; `pressed(event, message)` sends what a person pressed */
export function draw(at, v, pressed) {
  if (v.ok?.password) {
    const another = (symbols) => (e) => pressed(e, { do: "another", symbols });
    const plain = !/[^A-Za-z0-9]/.test(v.ok.password);
    return at.replaceChildren(
      el("button", { className: "row", onclick: (e) => pressed(e, { do: "use" }) }, el("span", { className: "words" }, el("span", { className: "name", textContent: "Use a strong password" }), el("span", { className: "sub made", textContent: v.ok.password }))),
      el("div", { className: "more" }, el("button", { textContent: "Another", onclick: another(!plain) }), el("button", { textContent: plain ? "With symbols" : "Without symbols", onclick: another(plain) })));
  }
  if (v.ok) {
    if (!v.ok.logins.length) return at.replaceChildren(note("No login saved for this site"));
    return at.replaceChildren(...v.ok.logins.map((l) => {
      const sub = el("span", { className: "sub", textContent: l.asks ? "Asks for your PIN: open it in Commonty" : l.near ? `Saved for ${l.near}` : l.user });
      const row = el("button", { className: "row" }, tile(l.name), el("span", { className: "words" }, el("span", { className: "name", textContent: l.name }), sub));
      row.onclick = (e) => {
        if (l.asks) return pressed(e, { do: "open" });
        // another host of the site: said, and pressed again
        if (l.near && !row.dataset.sure) { row.dataset.sure = "1"; sub.textContent = `Saved for ${l.near}. Press again to fill it here`; return; }
        pressed(e, { do: "fill", id: l.id, near: Boolean(l.near) });
      };
      return row;
    }));
  }
  const say = STATES[v.why] ?? [v.error ?? "Something went wrong"];
  at.replaceChildren(note(say[0], say[1], (e) => pressed(e, say[2])));
}

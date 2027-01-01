// What the menu and the popup both draw: the logins that fit, or why there
// are none to show, from the app's words alone
const COLOURS = ["#1D4470", "#1D5C42", "#8F3215", "#6B4510", "#2E6F8E", "#5B3E96", "#16304F"];
export const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids.filter(Boolean)); return e; };
export const tile = (name) => {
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
  quiet: ["Turned off in the settings of this extension"],
};

// the way to be left alone on this site; taken back in the popup's settings
export const never = (onclick) => el("div", { className: "more" }, el("button", { textContent: "Not on this site", onclick }));

/** The key that copies each part of the login chosen in the popup: the app's own letters */
export const KEYS = { user: "U", password: "C", code: "T" };

// beside a login in the popup: its parts to copy, for where filling is no help
const copying = (l, row, pressed) => {
  const part = (words, what) => el("button", { className: "quiet", textContent: words, title: `Key: ${KEYS[what]}`, ariaKeyShortcuts: KEYS[what], value: what, onclick: (e) => pressed(e, { do: "copy", what, id: l.id, user: l.user }) });
  // a login that asks for the PIN: Commonty's window takes it, and this one closes then
  const parts = el("div", { className: "parts", hidden: true }, l.user && part("User name", "user"),
    ...(l.asks ? [el("button", { className: "quiet", textContent: "Password in Commonty", onclick: (e) => pressed(e, { do: "open" }) })]
      : (!l.other || l.site) ? [part("Password", "password"), l.code && part("One-time code", "code"), !l.code && !l.other && !l.open && el("button", { className: "quiet", textContent: "Add a code from this page", onclick: (e) => pressed(e, { do: "picture", id: l.id }) }), l.more && el("button", { className: "quiet", textContent: "Notes and fields", onclick: (e) => pressed(e, { do: "more", id: l.id }) })] : []));
  if (!parts.children.length) return row;
  const more = el("button", { className: "quiet copies", textContent: "Copy", ariaLabel: `Copy from ${l.name}`, ariaExpanded: "false" });
  more.onclick = () => { parts.hidden = !parts.hidden; more.ariaExpanded = String(!parts.hidden); };
  const login = el("div", { className: "login" }, el("div", { className: "line" }, row, more), parts);
  login.dataset.id = l.id;
  login.dataset.asks = l.asks === true;
  return login;
};

// what is said under a login's parts; one box, the last asked for
const under = (at, id, ...kids) => {
  const login = [...at.querySelectorAll(".login")].find((l) => l.dataset.id === id);
  login?.querySelector(".own")?.remove();
  login?.append(el("div", { className: "own" }, ...kids));
};

/** What the QR code on the page sets up, as the picture says it, before it is
 *  kept; `is` null: none that the app can read */
export function drawPicture(at, id, is, pressed) {
  if (!is) return under(at, id, el("p", { className: "said", textContent: "No QR code that can be read here. Type the code's key in Commonty instead" }), el("button", { className: "quiet", textContent: "Open Commonty", onclick: (e) => pressed(e, { do: "open" }) }));
  under(at, id, el("p", { className: "said", textContent: "Add these one-time codes to this login?" }),
    el("div", { className: "field" }, el("span", { className: "words" }, el("span", { className: "said", textContent: is.site || "No site named" }), el("span", { className: "sub", textContent: is.account || "No account named" })),
      el("button", { className: "go", textContent: "Add", onclick: (e) => pressed(e, { do: "keepPicture", id }) })));
}

/** A login's note and its own fields, under its parts; a hidden one is not
 *  here, only its name, and the app copies it */
export function drawMore(at, id, v, pressed) {
  const field = (f) => el("div", { className: "field" }, el("span", { className: "words" }, el("span", { className: "sub", textContent: f.name || "Field" }), el("span", { className: "said", textContent: f.value ?? "Hidden" })),
    el("button", { className: "quiet", textContent: "Copy", ariaLabel: `Copy ${f.name || "field"}`, onclick: (e) => pressed(e, { do: "field", id, at: f.at }) }));
  under(at, id, ...v.fields.map(field), v.notes?.trim() ? el("p", { className: "said", textContent: v.notes }) : null);
}

/** The app's answer drawn into `at`; `pressed(event, message)` sends what a
 *  person pressed; `copies`: with each login's parts to copy */
export function draw(at, v, pressed, copies = false) {
  if (v.ok?.password) {
    const another = (symbols) => (e) => pressed(e, { do: "another", symbols });
    const plain = !/[^A-Za-z0-9]/.test(v.ok.password);
    return at.replaceChildren(
      el("button", { className: "row", onclick: (e) => { if (!v.frame || e.detail) pressed(e, { do: "use" }); } }, el("span", { className: "words" }, el("span", { className: "name", textContent: "Use a strong password" }), el("span", { className: "sub made", textContent: v.ok.password }))),
      el("div", { className: "more" }, el("button", { textContent: "Another", onclick: another(!plain) }), el("button", { textContent: plain ? "With symbols" : "Without symbols", onclick: another(plain) })));
  }
  // cards or addresses: the first, and the others after a press, so that
  // the page, which sees how high the menu is, cannot tell how many there are
  if (v.ok?.details) {
    const row = (d) => {
      const sub = el("span", { className: "sub", textContent: d.about });
      return el("button", { className: "row", onclick: (e) => { sub.textContent = d.asks ? "Enter your PIN in Commonty" : "Answer in Commonty"; pressed(e, { do: "detail", id: d.id }); } },
        tile(d.name), el("span", { className: "words" }, el("span", { className: "name", textContent: d.name }), sub));
    };
    return at.replaceChildren(...(v.all ? v.ok.details : v.ok.details.slice(0, 1)).map(row));
  }
  if (v.ok) {
    const keys = (v.ok.passkeys ?? []).map((l) => {
      const sub = el("span", { className: "sub", textContent: ["Passkey", l.user, l.asks && "Asks for your PIN"].filter(Boolean).join(" · ") });
      return el("button", { className: "row", onclick: (e) => { if (l.asks) sub.textContent = "Enter your PIN in Commonty"; pressed(e, { do: "sign", i: l.i }); } },
        tile(l.name), el("span", { className: "words" }, el("span", { className: "name", textContent: l.name }), sub));
    });
    if (!v.ok.logins.length && !keys.length) return at.replaceChildren(note(v.found ? "Nothing found" : "No login saved for this site"));
    return at.replaceChildren(...keys, ...v.ok.logins.map((l) => {
      const whole = (row) => copies ? copying(l, row, pressed) : row;
      // one of another site, from a search: that site is opened, nothing is filled here
      if (l.other) {
        const where = l.site ? new URL(l.site).host.replace(/^www\./, "") : "No website";
        return whole(el("button", { className: "row", onclick: (e) => pressed(e, { do: "go", id: l.id }) }, tile(l.name),
          el("span", { className: "words" }, el("span", { className: "name", textContent: l.name }), el("span", { className: "sub", textContent: [l.user, where].filter(Boolean).join(" · ") })),
          el("span", { className: "does", textContent: !l.site ? "Open app" : l.site.startsWith("https:") ? "Open and fill" : "Open site" })));
      }
      // what is said before a second press: another host of the site, or a site without encryption.
      // In a frame of another address than the page's, that address, whole: the page's own says nothing of it
      const twice = l.frame ? `This part of the page belongs to ${l.frame}` : [l.near && `Saved for ${l.near}`, l.open && "Not encrypted"].filter(Boolean).join(". ");
      const sub = el("span", { className: l.frame ? "sub whole" : "sub", textContent: l.frame ? [l.user, twice].filter(Boolean).join(" · ") : twice || (l.asks ? `${l.user ? `${l.user} · ` : ""}Asks for your PIN` : l.user) });
      const row = el("button", { className: "row" }, tile(l.name), el("span", { className: "words" }, el("span", { className: "name", textContent: l.name }), sub));
      row.onclick = (e) => {
        // there no key fills, neither the field's nor the menu's: a click has a count, a key none
        if (l.frame && !e.detail) { sub.textContent = `Click to fill. ${twice}`; return; }
        if (twice && !row.dataset.sure) { row.dataset.sure = "1"; sub.textContent = `Press again. ${twice}`; return; }
        // asked for in Commonty's own window, never here
        if (l.asks) sub.textContent = "Enter your PIN in Commonty";
        pressed(e, { do: "fill", id: l.id, near: Boolean(l.near || l.open), code: l.code === true });
      };
      return whole(row);
    }));
  }
  const say = STATES[v.why] ?? [v.error ?? "Something went wrong"];
  at.replaceChildren(note(say[0], say[1], (e) => pressed(e, say[2])));
}

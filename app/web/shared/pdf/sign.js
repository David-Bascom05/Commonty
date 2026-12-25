// Signing a PDF, and what its signatures say. A signature shows whether the
// PDF changed later, not who made it: that is said wherever one is made or
// shown.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";

const SHOWN = 3;
const STATE = {
  whole: "Nothing was changed since",
  added: "Something was added or changed after it",
  broken: "Does not match: the PDF was changed after it was signed, or is damaged",
  unknown: "Cannot be checked here",
};

// the signatures (`{ signatures, more }`), to stand over the pages: in words
// of ours what they come to, and under it each with its name in a place of
// its own, so that a name cannot pass for the words
export function signatureNotices({ signatures: all, more }) {
  if (!all.length) return [];
  const is = (state) => all.some((s) => s.state === state);
  const [tone, text] = is("broken") ? ["warn", "A signature does not match any more."]
    : is("unknown") ? ["wait", "Not every signature can be checked here."]
      // one over the whole file is over the ones before it too
      : is("whole") ? ["ok", "Nothing was changed since this PDF was signed."]
        : ["wait", "Something was added or changed after this PDF was signed."];
  // every one that is broken, and the last ones, which are over those before
  const left = Math.max(0, SHOWN - all.filter((s) => s.state === "broken").length);
  const last = all.filter((s) => s.state !== "broken").slice(left ? -left : all.length);
  const shown = all.filter((s) => s.state === "broken" || last.includes(s));
  const rest = all.length - shown.length;
  return [
    el("c-notice", { tone, text: `${text} Commonty does not check who signed.` }),
    el("ul", {}, ...shown.map(({ name, day, state }) => el("li", {},
      el("b", { text: name || "No name", dir: "auto" }),
      day ? el("span", { text: new Date(`${day}T12:00:00Z`).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric", timeZone: "UTC" }) }) : null,
      el("span", { text: STATE[state] }))),
    rest || more ? el("li", {}, el("span", { text: more ? "There are earlier ones. Only the last 20 are read." : `${rest} earlier` })) : null),
  ];
}

// asks for the name; onSigned(answer) once the signed version is saved
export function signPdf({ ask, onSigned }) {
  const name = el("c-field", { label: "Your name", maxlength: 100, autocomplete: "name" });
  let busy = false;
  let left = false;
  const go = el("c-button", { label: "Sign", variant: "primary", size: "tiny", onclick: sign });
  const wrong = el("div");
  const body = el("div", { className: "pdfv-ask" }, name,
    el("p", { className: "c-popup-text", text: "This shows whether the PDF is changed later. It does not prove who you are: other programs will say that the signer is unknown. To put a written signature on a page, use Mark first." }),
    wrong);
  // left while it is signed: it stops, or if it was saved already the viewer shows that
  const p = popup({ title: "Sign this PDF", className: "small", body, onclose: () => {
    left = true;
    if (busy) ask({ do: "stop" }).catch(() => {}); // it is done already, or the PDF is closed, which stops it too
  }, foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "tiny", onclick: () => p.close() }), go] });
  name.focus();
  body.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); sign(); } });

  async function sign() {
    if (busy) return;
    wrong.replaceChildren();
    name.error = name.value.trim() ? null : "Write your name.";
    if (name.error) { name.focus(); return; }
    busy = go.disabled = true;
    try {
      const r = await ask({ do: "sign", name: name.value.trim() });
      busy = false;
      if (!left) p.close();
      onSigned(r);
    } catch (e) {
      if (!left) wrong.replaceChildren(el("c-notice", { tone: "warn", text: `Not signed: ${String(e)}` }));
    }
    busy = go.disabled = false;
  }
  return p;
}

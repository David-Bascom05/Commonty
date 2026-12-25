// Signing a PDF with this device's key, and what its signatures say. A
// signature shows whether the PDF changed later, not who made it: that is
// said wherever one is made or shown.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";

const SHOWN = 3;

function says({ name, day, state }) {
  const who = name ? `“${name}”` : "someone";
  // the day alone, whatever the time zone here
  const on = day ? ` on ${new Date(`${day}T12:00:00Z`).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric", timeZone: "UTC" })}` : "";
  return {
    whole: `Signed as ${who}${on}. Nothing was changed since.`,
    added: `Signed as ${who}${on}. Something was added or changed after that.`,
    broken: `The signature of ${who} does not match any more: this PDF was changed after it was signed, or is damaged.`,
    unknown: `Signed as ${who}${on}, in a way Commonty cannot check.`,
  }[state];
}

// the signatures, as notices to stand over the pages
export function signatureNotices(list) {
  const worst = list.some((s) => s.state === "broken") ? "warn" : list.every((s) => s.state === "whole") ? "ok" : "wait";
  const more = list.length - SHOWN;
  // the last ones say the most: each is over those before
  const lines = [...list.slice(-SHOWN).map(says), ...(more > 0 ? [`${more} earlier.`] : []), "Commonty does not check who signed."];
  return list.length ? [el("c-notice", { tone: worst === "warn" || worst === "ok" ? worst : undefined, text: lines.join(" ") })] : [];
}

// asks for the name, and the PIN where this device wants it; onSigned(answer)
export function signPdf({ ask, onSigned }) {
  const name = el("c-field", { label: "Your name", maxlength: 100, autocomplete: "name" });
  const rest = el("div");
  let pin = null;
  let busy = false;
  const go = el("c-button", { label: "Sign", variant: "primary", size: "tiny", onclick: sign });
  const wrong = el("div");
  const body = el("div", { className: "pdfv-ask" }, name,
    el("p", { className: "c-popup-text", text: "This shows whether the PDF is changed later. It does not prove who you are: other programs will say that the signer is unknown. To put a written signature on a page, use Mark first." }),
    rest, wrong);
  const p = popup({ title: "Sign this PDF", className: "small", body, foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "tiny", onclick: () => p.close() }), go] });
  name.focus();
  body.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); sign(); } });

  async function sign() {
    if (busy) return;
    wrong.replaceChildren();
    name.error = name.value.trim() ? null : "Write your name.";
    if (name.error) { name.focus(); return; }
    if (pin && !pin.complete) { pin.focus(); return; }
    busy = go.disabled = true;
    const typed = pin?.value ?? null;
    if (pin) pin.value = "";
    try {
      const r = await ask({ do: "sign", name: name.value.trim(), pin: typed });
      if (r.pin) {
        rest.replaceChildren(pin = el("c-pin", { label: "Device PIN" }));
        pin.focus();
      } else {
        p.close();
        onSigned(r);
      }
    } catch (e) {
      wrong.replaceChildren(el("c-notice", { tone: "warn", text: `Not signed: ${String(e)}` }));
      pin?.focus();
    }
    busy = go.disabled = false;
  }
  return p;
}

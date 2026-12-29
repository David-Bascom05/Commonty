// What runs over a PDF's pages: their numbers, words at the top or the bottom, or a watermark. They go into the
// PDF itself, so other programs show them too, and can be changed and taken off
// here again.
//
//   pageNumbers({ ask, count, had, onSaved })
//   pageWords({ ask, count, had, onSaved })
//   pageWatermark({ ask, had, picture, onSaved })
//   numberPdfs({ call, names, onDone })   several PDFs of Files, the numbers of one going on in the next
//     - call(action): the way to the shell's `pdf` command; onDone(says): so many copies are saved
//
// - count: how many pages there are
// - had: whether the PDF has some already
// - picture(n): the address of a picture the shell holds
// - onSaved({ session, pages, beside }, says): the PDF is saved with them, or without
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { choosePicture } from "./add.js";

const SAYS = [["{n}", "1"], ["Page {n}", "Page 1"], ["{n} of {of}", "1 of 9"], ["Page {n} of {of}", "Page 1 of 9"], ["{n:6}", "000001"]];
const PLACES = ["Bottom left", "Bottom middle", "Bottom right", "Top left", "Top middle", "Top right"];
const SIZES = [8, 10, 12, 16];
const MOST = 120;          // letters a person types
const placed = (value) => el("c-select", { label: "Place", options: PLACES.map((label, i) => ({ value: String(i), label })), value });
const lettered = () => el("c-select", { label: "Letters", options: SIZES.map((n) => ({ value: String(n), label: `${n} points` })), value: "10" });
const begins = () => el("c-field", { label: "Begin on page", inputmode: "numeric", value: "1" });
const whole = (f, least, most) => /^[0-9]{1,9}$/.test(f.value.trim()) && Number(f.value) >= least && Number(f.value) <= most ? Number(f.value) : null;
// what the shell is told of a place, and the first page
const where = (place, size, from) => ({ top: Number(place.value) > 2, side: Number(place.value) % 3, size: Number(size.value), from: from - 1 });

// the popup of either: `text()` is what is to be put on, or null where something is not right yet
function asked({ title, kind, body, first, had, text, offs, ask, onSaved, says }) {
  const button = (label, onclick, variant = "secondary") => el("c-button", { label, variant, size: "tiny", onclick });
  const wrong = el("div");
  const saves = button("Save", () => put(true), "primary");
  const takes = button("Take off", () => put(false));
  takes.hidden = !had;
  const p = popup({ title, className: "small", body: el("div", { className: "pdfv-ask" }, body, wrong), foot: [takes, button("Cancel", () => p.close()), saves] });
  first.focus?.();

  async function put(on) {
    if (saves.disabled) return;
    const run = on ? text() : {};
    if (!run) return;
    saves.disabled = takes.disabled = true;
    wrong.replaceChildren();
    try {
      const saved = await ask({ do: "save", run: { kind, ...run } });
      p.close();
      onSaved(saved, on ? says : offs);
    } catch (e) {
      saves.disabled = takes.disabled = false;
      wrong.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }));
    }
  }
  return { p, enter: (f) => f.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); put(true); } }) };
}

export function pageNumbers({ ask, count, had, onSaved }) {
  const how = el("c-select", { label: "What they say", options: SAYS.map(([value, label]) => ({ value, label })), value: "{n}" });
  const words = el("c-field", { label: "Words before the number", placeholder: "None", maxlength: MOST });
  const place = placed("1"), size = lettered(), from = begins();
  const first = el("c-field", { label: "With number", inputmode: "numeric", value: "1" });
  const looks = el("p", { className: "c-popup-text", role: "status" });
  const said = () => [words.value.trim(), how.value].filter(Boolean).join(" ");
  // what the first and the last page to have one will say
  function show() {
    from.error = first.error = "";
    const a = whole(from, 1, count), n = whole(first, 0, 999999999);
    if (a === null || n === null) { looks.textContent = ""; return; }
    const last = n + count - a, one = (i) => said().replace("{n:6}", String(i).padStart(6, "0")).replace("{n}", String(i)).replace("{of}", String(last));
    looks.textContent = a === count ? `Page ${a}: “${one(n)}”` : `Page ${a}: “${one(n)}”, page ${count}: “${one(last)}”`;
  }
  for (const f of [how, words, from, first]) for (const type of ["input", "change"]) f.addEventListener(type, show);
  show();
  const { enter } = asked({ title: "Page numbers", kind: "numbers", had, ask, onSaved, says: "The pages are numbered.", offs: "The page numbers are taken off.", first: how,
    body: el("div", { className: "pdfv-ask" }, how, words, el("div", { className: "pdfv-two" }, place, size), el("div", { className: "pdfv-two" }, from, first), looks),
    text() {
      const a = whole(from, 1, count), n = whole(first, 0, 999999999);
      if (a === null) { from.error = `Type a page from 1 to ${count}.`; from.focus(); return null; }
      if (n === null) { first.error = "Type a whole number."; first.focus(); return null; }
      return { text: said(), ...where(place, size, a), first: n };
    } });
  for (const f of [words, from, first]) enter(f);
}

export function pageWords({ ask, count, had, onSaved }) {
  const words = el("c-field", { label: "Words", placeholder: "Rental contract", maxlength: MOST });
  const place = placed("3"), size = lettered(), from = begins();
  const { enter } = asked({ title: "Words on every page", kind: "words", had, ask, onSaved, says: "The words are on the pages.", offs: "The words are taken off.", first: words,
    body: el("div", { className: "pdfv-ask" }, words, el("div", { className: "pdfv-two" }, place, size), from),
    text() {
      const a = whole(from, 1, count);
      if (!words.value.trim()) { words.error = "Type the words."; words.focus(); return null; }
      if (a === null) { from.error = `Type a page from 1 to ${count}.`; from.focus(); return null; }
      return { text: words.value.trim(), ...where(place, size, a) };
    } });
  for (const f of [words, from]) { f.addEventListener("input", () => { f.error = ""; }); enter(f); }
}

export function pageWatermark({ ask, had, picture, onSaved }) {
  let got = null;            // the picture chosen, which the shell holds
  const words = el("c-field", { label: "Words", placeholder: "Draft", maxlength: 60 });
  const shows = el("div");
  const none = el("div");
  const chooses = el("c-button", { label: "Choose a picture", variant: "secondary", size: "tiny", onclick: () => choosePicture(ask, (one) => {
    got = one;
    none.replaceChildren();
    shows.replaceChildren(el("img", { className: "pdfv-mild", alt: "The picture chosen", src: picture(one.picture) }));
    chooses.label = "Choose another";
  }) });
  const drawn = el("div", { className: "pdfv-ask", hidden: true }, shows, none, chooses);
  const which = el("c-choice", { cols: 1, value: "words", options: [
    { value: "words", label: "Words", line: "Large and pale, from corner to corner." },
    { value: "picture", label: "A picture", line: "Pale, in the middle, such as a logo." }] });
  which.addEventListener("change", (e) => { words.hidden = e.detail === "picture"; drawn.hidden = !words.hidden; });
  const { enter } = asked({ title: "Watermark", kind: "watermark", had, ask, onSaved, says: "Every page has the watermark.", offs: "The watermark is taken off.", first: words,
    body: el("div", { className: "pdfv-ask" }, which, words, drawn),
    text() {
      if (which.value === "picture") {
        if (!got) none.replaceChildren(el("c-notice", { tone: "warn", text: "Choose a picture first." }));
        return got && { picture: got.picture };
      }
      if (!words.value.trim()) { words.error = "Type the words."; words.focus(); return null; }
      return { text: words.value.trim() };
    } });
  words.addEventListener("input", () => { words.error = ""; });
  enter(words);
}

// The numbers of the first go on in the second, and so on. Each is looked at
// before any is written, and gets a copy beside it
export function numberPdfs({ call, names, onDone }) {
  const how = el("c-select", { label: "What they say", options: [["{n:6}", "000001"], ["{n}", "1"], ["Page {n}", "Page 1"]].map(([value, label]) => ({ value, label })), value: "{n:6}" });
  const words = el("c-field", { label: "Words before the number", placeholder: "None", maxlength: MOST });
  const place = placed("2"), size = lettered();
  const first = el("c-field", { label: "Begin with number", inputmode: "numeric", value: "1" });
  const list = el("ol", { className: "pdfv-runs", ariaLabel: "The PDFs, in this order" });
  const looks = el("p", { className: "c-popup-text", role: "status" });
  const wrong = el("div");
  const saves = el("c-button", { label: "Save", variant: "primary", size: "tiny", disabled: true, onclick: save });
  const pages = [];          // how many each has, once it was looked at
  let gone = false, going = false;
  const p = popup({ title: "Number the pages", className: "small", onclose: () => { gone = true; }, body: el("div", { className: "pdfv-ask" },
    el("p", { className: "c-popup-text", text: "The numbers run on from one PDF to the next. Each is saved as a copy beside its original, which stays as it is." }),
    how, words, el("div", { className: "pdfv-two" }, place, size), first, list, looks, wrong),
  foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "tiny", onclick: () => p.close() }), saves] });

  const last = (name) => name.split("/").at(-1);
  const said = () => [words.value.trim(), how.value].filter(Boolean).join(" ");
  const one = (n) => said().replace("{n:6}", String(n).padStart(6, "0")).replace("{n}", String(n));
  const ready = () => pages.length === names.length && !going;
  function show() {
    first.error = "";
    let n = whole(first, 0, 999999999);
    list.replaceChildren(...names.map((name, i) => {
      let says = "";
      if (n !== null && pages[i]) { says = pages[i] === 1 ? one(n) : `${one(n)} to ${one(n + pages[i] - 1)}`; n += pages[i]; }
      return el("li", {}, el("b", { text: last(name), title: name }), el("span", { text: says }));
    }));
  }
  for (const f of [how, words, first]) for (const type of ["input", "change"]) f.addEventListener(type, show);
  for (const f of [words, first]) f.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); save(); } });

  async function look() {
    show();
    for (const [i, name] of names.entries()) {
      looks.textContent = `Looking at ${i + 1} of ${names.length}…`;
      try { pages.push((await call({ do: "numberable", name })).pages); } catch (e) {
        if (gone) return;
        looks.textContent = "";
        wrong.replaceChildren(el("c-notice", { failure: `“${last(name)}” cannot be numbered, so none is. ${String(e)}` }));
        return;
      }
      if (gone) return;
      show();
    }
    looks.textContent = "";
    saves.disabled = false;
  }

  async function save() {
    if (!ready()) return;
    let n = whole(first, 0, 999999999);
    if (n === null) { first.error = "Type a whole number."; first.focus(); return; }
    const how1 = { text: said(), ...where(place, size, 1) };
    const fields = [how, words, place, size, first, saves];
    going = true;
    fields.forEach((f) => { f.disabled = true; });
    wrong.replaceChildren();
    let made = 0;
    const says = () => made === 1 ? "One numbered copy is saved beside its original." : `${made} numbered copies are saved beside their originals.`;
    try {
      for (const name of names) {
        // closed meanwhile, it stops after the one being saved
        if (gone) { if (made) onDone(`Stopped. ${says()}`); return; }
        looks.textContent = `Saving ${made + 1} of ${names.length}…`;
        n = (await call({ do: "numbered", name, ...how1, first: n })).next;
        made += 1;
      }
      if (!gone) p.close();
      onDone(says());
    } catch (e) {
      if (gone) { if (made) onDone(`Stopped. ${says()}`); return; }
      // what is saved is saved: the same again would make them twice
      looks.textContent = "";
      wrong.replaceChildren(el("c-notice", { failure: `${made ? `${says()} “${last(names[made])}” and what follows it are not.` : "Not saved."} ${String(e)}` }));
      if (!made) { going = false; fields.forEach((f) => { f.disabled = false; }); }
    }
  }
  look();
  return p;
}

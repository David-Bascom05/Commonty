"use strict";

// The panel's state as a pure function of Monty's typed records (docs/design/
// monty.md, Typed requests). No DOM here, so node tests run it.

export function empty() {
  return { lines: [], buttons: [], ask: null, routineAsk: null, working: false, noModel: false, go: null, guides: [], tours: [], tour: null };
}

export function member(state, text) {
  return { ...state, lines: [...state.lines, { who: "member", text }], buttons: [], working: true, noModel: false, guides: [], tours: [], tour: null };
}

// the guides (help.js) and tours (tours.js) for the message, beside whatever he says
export function guided(state, guides, tours = []) {
  return { ...state, guides, tours };
}

// one record in; text is only ever data, drawn with textContent by the view
export function apply(state, rec) {
  const s = { ...state };
  switch (rec.t) {
    case "working": s.working = true; break;
    case "step": s.lines = [...s.lines, { who: "step", text: String(rec.text) }]; break;
    case "text": s.lines = [...s.lines, { who: "monty", text: String(rec.text) }]; s.working = false; break;
    case "buttons": s.buttons = (rec.buttons || []).map((b) => ({ id: b.id, label: String(b.label) })); s.working = false; break;
    case "ask": s.ask = { id: rec.id, text: String(rec.text), always: Boolean(rec.always) }; s.working = false; break;
    case "routine-ask": s.routineAsk = { id: rec.id, text: String(rec.text), buttons: rec.buttons }; s.working = false; break;
    case "go": s.go = { place: rec.place, item: rec.item ?? null }; s.guides = []; s.tours = []; s.working = false; break;
    case "no-model": s.noModel = true; s.working = false; break;
    case "done": s.working = false; break;
    default: break;
  }
  return s;
}

export function applyAll(state, recs) {
  return recs.reduce(apply, state);
}

// what the "Monty can see" chip says; tapping it shows the exact state sent
export function chip(app, title, selected) {
  const parts = [app, title].filter(Boolean);
  if (selected) parts.push(`${selected} selected`);
  return `Monty can see: ${parts.join(", ")}`;
}

"use strict";

// The panel's state as a pure function of Monty's typed records (docs/design/
// monty.md, Typed requests). No DOM here, so node tests run it.

export function empty() {
  return { lines: [], buttons: [], ask: null, routineAsk: null, working: false, noModel: false, go: null, saying: "", guides: [], tours: [], tour: null, others: [], execute: null, now: null, open: null };
}

// what was written of an answer that ended early stays, as a line
function kept(s) {
  return s.saying.trim() ? { ...s, lines: [...s.lines, { who: "monty", text: s.saying.trim() }], saying: "" } : { ...s, saying: "" };
}

export function member(state, text) {
  const s = kept(state);
  return { ...s, lines: [...s.lines, { who: "member", text }], buttons: [], ask: null, working: true, noModel: false, guides: [], tours: [], tour: null, others: [], open: null };
}

// the guides (help.js) and tours (tours.js) for the message, beside whatever he says
export function guided(state, guides, tours = []) {
  return { ...state, guides, tours };
}

// whom he asks, said once: before the first message to them. A company is told what it gets
export function asked(state, who) {
  if (!who.away || state.lines.some((l) => l.who === "asks" && l.by === who.id)) return state;
  return { ...state, lines: [...state.lines, { who: "asks", by: who.id, text: `Monty asks ${who.name}: it gets your question, this conversation and the app's name.` }] };
}

// the one asked did not answer: why, and the others to press
export function failed(state, why, others) {
  const s = kept(state);
  return { ...s, working: false, noModel: false, buttons: [], lines: [...s.lines, { who: "monty", text: String(why) }], others };
}

// words of the answer as they are written
export function words(state, text) {
  return { ...state, saying: state.saying + String(text) };
}

// one record in; text is only ever data, drawn with textContent by the view
export function apply(state, rec) {
  const s = { ...state };
  switch (rec.t) {
    case "working": s.working = true; break;
    case "step": s.lines = [...s.lines, { who: "step", text: String(rec.text) }]; break;
    case "text": s.lines = [...s.lines, { who: "monty", text: String(rec.text) }]; s.saying = ""; s.working = false; break;
    case "buttons": s.buttons = (rec.buttons || []).map((b) => ({ id: b.id, label: String(b.label) })); s.saying = ""; s.working = false; break;
    case "ask": s.ask = { id: rec.id, text: String(rec.text), always: Boolean(rec.always), action: rec.action ?? null, args: rec.args ?? {} }; s.saying = ""; s.working = false; break;
    case "execute": s.execute = String(rec.action); break;
    case "now": s.now = { id: rec.id, action: String(rec.action), args: rec.args ?? {} }; s.saying = ""; break;
    case "routine-ask": s.routineAsk = { id: rec.id, text: String(rec.text), buttons: rec.buttons }; s.working = false; break;
    case "go": s.go = { place: rec.place, item: rec.item ?? null }; s.guides = []; s.tours = []; s.saying = ""; s.working = false; break;
    case "guides": s.guides = (rec.guides || []).map((g) => ({ id: String(g.id), title: String(g.title) })); break;
    case "no-model": s.noModel = true; s.working = false; break;
    case "done": return { ...kept(s), working: false };
    default: break;
  }
  return s;
}

export function applyAll(state, recs) {
  return recs.reduce(apply, state);
}

// what the "Monty can see" chip says; tapping it shows the exact state sent
export function chip(app, title, selected) {
  // an app's own page is called as the app is: said once
  const parts = [app.toLowerCase() === title.toLowerCase() ? "" : app, title].filter(Boolean);
  if (selected) parts.push(`${selected} selected`);
  return `Monty can see: ${parts.join(", ")}`;
}

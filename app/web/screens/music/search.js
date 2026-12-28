import { fail } from "../../app.js";
import { el, icon } from "../../kit/dom.js";

// What to play while the words are typed into the header's search: names from
// this device alone, the best first (docs/design/music.md). Enter takes the
// one lit, the arrows move it, Esc closes the list. Before a letter is typed:
// the searches made before, and the genres.
//
// `here()`: whether Music is on the screen, `opened()`: with its library;
// `cover(name, art, shape)`;
// `typed(words)`: at each letter; `names(words, found)`: what was found;
// `choose(name)`, `play(name)` (null: that kind only opens), `genre(g)`,
// `search(words)`: the words as they are; `ownOnly()`: the person's own music
// alone is searched; `scope(then)`: the two buttons that choose it.

const KINDS = { song: "Song", album: "Album", artist: "Artist", playlist: "Playlist", station: "Station" };

export function suggestions({ here, opened, ask, cover, typed, ownOnly, scope, names, choose, play, genre, search }) {
  let box = null;
  // the rows an arrow goes to: { node, take }; the one lit; the words they are for
  let rows = [];
  let at = -1;
  let words = null;
  let asked = 0;
  // Enter came before the list for the words did: it is taken when the list is here
  let entered = false;
  // typed before the library was open: the list comes when it is
  let early = false;

  const field = () => document.querySelector("c-header")?.searchField;

  function light(i) {
    at = i;
    rows.forEach((r, n) => { r.node.classList.toggle("on", n === i); r.node.ariaSelected = String(n === i); });
    rows[i]?.node.scrollIntoView({ block: "nearest" });
    const f = field();
    if (f) f.ariaActiveDescendantElement = rows[i]?.node ?? null;
  }

  function close() {
    asked++;
    entered = early = false;
    words = null;
    rows = [];
    at = -1;
    box?.remove();
    box = null;
    const f = field();
    if (f) f.role = f.ariaExpanded = f.ariaControlsElements = f.ariaActiveDescendantElement = null;
  }
  // chosen: the list goes, and on a phone the field with it
  function done(act) {
    close();
    field()?.blur();
    document.querySelector("c-header")?.classList.remove("searching");
    act();
  }

  function place() {
    const f = field()?.closest("label")?.getBoundingClientRect();
    if (!box || !f) return;
    const narrow = innerWidth <= 720;
    const width = narrow ? innerWidth : Math.max(f.width, 480);
    box.style.left = `${narrow ? 0 : Math.max(8, Math.min(f.left + (f.width - width) / 2, innerWidth - width - 8))}px`;
    box.style.width = `${width}px`;
    box.style.top = `${f.bottom + 8}px`;
  }

  function option(take, ...inside) {
    const node = el("div", { className: "mu-sug", role: "option", id: `mu-sug-${rows.length}`, ariaSelected: "false", onclick: () => done(take) }, ...inside);
    rows.push({ node, take });
    return node;
  }
  // the list is steered from the field: its buttons are pressed, never stops of the keyboard's own
  const side = (label, name, onclick) => el("button", { type: "button", className: "mu-ctl", tabIndex: -1, ariaLabel: label, onclick: (e) => { e.stopPropagation(); onclick(); } }, icon(name)); // in the list
  const again = (r) => ask(r).then(() => { if (box) read(); }, fail);

  function draw(r) {
    rows = [];
    let inside;
    if (r.names) {
      inside = r.names.map((n) => {
        const plays = n.kind === "search" ? null : play(n);
        return option(() => choose(n), plays ? side(`Play ${n.title}`, "play", () => done(plays)) : el("span", { className: "mu-noplay" }), n.kind === "search" ? el("span", { className: "mu-art none" }, icon("search")) : cover(n.title, n.art, n.kind === "artist" ? "round" : ""),
          el("span", { className: "what" }, el("b", { text: n.title }), n.kind === "search" ? null : el("small", { text: [KINDS[n.kind], n.by].filter(Boolean).join(" · ") })));
      });
    } else {
      inside = [
        scope(read), // in the list
        ...(r.recent.length ? [el("div", { className: "mu-sughead" }, el("b", { text: "Recent searches" }),
          el("button", { type: "button", className: "mu-link", tabIndex: -1, text: "Clear all", onclick: () => again({ do: "catalogueRecent", op: "clear" }) }))] : []), // in the list
        ...r.recent.map((w) => option(() => search(w), el("span", { className: "mu-art none" }, icon("search")), el("span", { className: "what" }, el("b", { text: w })),
          side(`Forget ${w}`, "x", () => again({ do: "catalogueRecent", op: "remove", words: w })))),
        ...(r.genres.length && !ownOnly() ? [el("div", { className: "mu-sughead" }, el("b", { text: "Genres" })),
          el("div", { className: "mu-chips" }, ...r.genres.map((g) => el("button", { type: "button", className: "mu-chip", text: g.title, onclick: () => done(() => genre(g)) })))] : []), // in the list
      ];
    }
    if (!inside.length) { box?.remove(); box = null; return; }
    if (!box) {
      box = el("div", { className: "mu-sugs", role: "listbox", id: "mu-sugs", ariaLabel: "Suggestions",
        // a press here leaves the words' field as it is
        onpointerdown: (e) => e.preventDefault(), onmousedown: (e) => e.preventDefault() });
      document.querySelector(".mu-page")?.append(box);
    }
    box.replaceChildren(...inside);
    place();
    const f = field();
    f.role = "combobox";
    f.ariaControlsElements = [box];
    f.ariaExpanded = "true";
    light(r.names ? 0 : -1);
  }

  // the list stands as it is until the one for the newest words is here
  function read() {
    const mine = ++asked;
    const now = field().value;
    const answer = (r) => {
      if (mine !== asked || !opened()) return;
      words = now;
      if (r.names && ownOnly()) r = { ...r, names: r.names.filter((n) => !n.source) };
      draw(r);
      if (r.names) names(now, r.names);
      if (entered) pick();
    };
    ask({ do: "catalogueSuggest", words: now }).then(answer, () => answer(now.trim() ? { names: [] } : { recent: [], genres: [] }));
  }

  function pick() {
    entered = false;
    const now = field().value.trim();
    if (rows[at]) done(rows[at].take);
    else if (now) done(() => search(now));
  }

  const mine = (e) => opened() && e.target === field();
  document.addEventListener("focusin", (e) => { if (mine(e)) read(); });
  document.addEventListener("focusout", (e) => { if (mine(e) && !box?.contains(e.relatedTarget)) close(); });
  document.addEventListener("input", (e) => {
    if (!here() || e.target !== field()) return;
    if (opened()) read();
    else early = true;
    typed(e.target.value);
  });
  document.addEventListener("pointerdown", (e) => { if (box && !box.contains(e.target) && !mine(e)) close(); }, true);
  addEventListener("resize", place);
  // before the header's own keys: Enter there searches, Esc puts the field away
  document.addEventListener("keydown", (e) => {
    // before the library is open the header's own Enter searches
    if (e.key === "Enter" && !e.isComposing) early = false;
    if (!mine(e) || e.isComposing) return;
    if (e.key === "Enter") {
      if (words === e.target.value) pick();
      else { entered = true; read(); }
    } else if (e.key === "Escape" && box) close();
    else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && rows.length) {
      const way = e.key === "ArrowDown" ? 1 : -1;
      light(at < 0 ? (way > 0 ? 0 : rows.length - 1) : (at + way + rows.length) % rows.length);
    } else if (e.key === "ArrowDown" && !box) read();
    else return;
    e.preventDefault();
    e.stopPropagation();
  }, true);
  return { close, ready() { if (early && document.activeElement === field()) read(); early = false; } };
}

// The open player: what plays and what is known of it. Its cover, its names and the list it plays
// from, the songs that follow, its lyrics, the rest of its album, and more by who made it. A part
// nothing is known for is not there.
"use strict";

import { el, icon } from "../../kit/dom.js";

const NEXT = 5; // songs shown of the queue, and of the album

// From music.js: `ask`, `status()`, `library()` whole, `songs()`, `fill`, `cover`, `lead` (a name that
// opens its page), `round` (an icon button), `recordCard`, `albumCard`, `play`, `playRecord`, `jump(at)`,
// `keep(button)`, `close()`, `open(view)`
export function hub(music) {
  const { ask, status, library, songs, fill, cover, lead, round } = music;
  let box = null, now = null;
  let queued = {}; // names of the songs in the queue that are not the library's
  let known = null; // of the song on show: { key, lyrics, found, tracks, others }

  // this device's copy first, then the catalogue's when there is none or it is old
  const look = (action, take) => {
    const of = known;
    const step = (kept) => ask({ ...action, kept }).then((r) => { if (known === of && take(r)) draw(); return r; });
    step(true).then((r) => (r.old || !(r.found || r.items) ? step(false) : r)).catch(() => {}); // the part is left out; under Recent errors
  };
  function learn() {
    const s = status(), r = s.podcast?.record;
    const key = `${s.track}\n${r?.song ?? ""}`;
    if (known?.key === key) return;
    const was = known;
    known = { key };
    if (now.cur?.lyrics) {
      const of = known;
      ask({ do: "lyrics", track: s.track }).then((l) => { if (known === of) { known.lyrics = l; draw(); } }, () => {}); // the same
    }
    const e = s.podcast?.feed ? s.podcast : null;
    if (e) {
      const of = known;
      ask({ do: "podcastChapters", url: e.feed, episode: e.episode }).then((c) => { if (known === of) { known.chapters = c.chapters; draw(); } }, () => {}); // the same
    }
    if (!r) return;
    // the next song of the same record: what is known of it stays
    if (was?.found?.id === r.id && was.found.source === r.source) Object.assign(known, { found: was.found, tracks: was.tracks });
    else look({ do: "catalogueAlbum", source: r.source, id: r.id }, (a) => { if (!a.found) return false; Object.assign(known, { found: a.found, tracks: a.songs ?? [] }); return true; });
    const by = now.by?.name;
    if (by && was?.maker === `${r.source}/${by}`) Object.assign(known, { maker: was.maker, others: was.others });
    else if (by) look({ do: "catalogueArtist", source: r.source, name: by }, (a) => { if (!a.items) return false; Object.assign(known, { maker: `${r.source}/${by}`, others: a.items }); return true; });
  }

  const row = (key, x, press) => ({ name: key, of: [x.title, x.by, x.art], draw: () => {
    const n = el("button", { type: "button", className: "mu-q", onclick: () => n.__press() }, el("span", { className: "mu-qp" }, icon("play")), cover(x.title, x.art), // a row of songs as in the queue, not a button's look
      el("span", {}, el("b", { text: x.title }), el("small", { text: x.by || "Unknown artist" })));
    return n;
  }, again: (n) => { n.__press = press; } });
  const part = (name, title, inside, className = "") => ({ name, of: [className], draw: () => el("section", { className: `mu-hubpart ${className}`.trim() }, el("h2", {}), el("div", {})),
    again: (n) => { fill(n.firstChild, [{ name: "title", of: [typeof title === "string" ? title : title.name, title.to ?? null], draw: () => (typeof title === "string" ? el("span", { text: title }) : lead(title, "")) }]); fill(n.lastChild, inside); } });

  // the songs that follow in the queue
  function next() {
    const s = status(), all = songs();
    const ids = s.order.slice(s.at + 1, s.at + 1 + NEXT).map((i) => [i, s.queue[i]]);
    if (ids.some(([, id]) => !all.has(id) && !queued[id])) {
      const was = s.queue.join();
      ask({ do: "queued" }).then((q) => { const more = ids.some(([, id]) => q[id] && !queued[id]); queued = q; if (more && status()?.queue.join() === was) draw(); }, () => {}); // one without its name is left out
    }
    const rows = ids.map(([i, id], n) => {
      const own = all.get(id), q = queued[id];
      return (own || q) && row(`${n} ${id}`, own ? { title: own.title, by: own.artist, art: own.art } : { title: q.title, by: q.show, art: q.art }, () => music.jump(i));
    }).filter(Boolean);
    return rows;
  }
  function lyrics() {
    const l = known.lyrics;
    const lines = l?.synced?.length ? l.synced : l?.plain ? [[null, l.plain]] : [];
    return lines.length > 0 && { ...part("lyrics", "Lyrics", lines.map(([ms, text], i) => ({ name: `${i}`, of: [text], draw: () => { const p = el("p", { text }); p.__ms = ms; return p; } })), "mu-hublyrics") };
  }
  // an episode's chapters: each leads to where it begins
  function chapters() {
    const all = known.chapters ?? [];
    return all.length > 0 && part("chapters", "Chapters", all.map((c, i) => ({ name: `${i}`, of: [c.ms, c.title], draw: () => {
      const n = el("button", { type: "button", className: "mu-q", onclick: () => music.seek(c.ms) }, el("span", { className: "mu-chaptime", text: music.clock(c.ms) }), el("b", { text: c.title })); // a row, as in the queue
      n.__ms = c.ms;
      return n;
    } })), "mu-chapters");
  }
  // the rest of the album the song is on, without the songs that stand under Next
  function album(after) {
    const there = new Set(after.map((x) => x.of.slice(0, 2).join("\n"))), rests = (all) => all.filter((x) => !there.has(x.of.slice(0, 2).join("\n"))).slice(0, NEXT);
    const s = status(), r = s.podcast?.record;
    if (r) {
      const rest = rests((known.tracks ?? []).filter((x) => x.id !== r.song).map((x) => row(x.id, { title: x.title, by: x.by || known.found.by, art: known.found.art }, () => music.playRecord(known.found, x))));
      return rest.length > 0 && part("album", { name: `More from ${known.found.title}`, to: now.of?.to }, rest);
    }
    const a = now.of?.to.kind === "album" && library().albums.find((x) => x.id === now.of.to.id);
    const all = songs(), rest = a ? rests(a.tracks.filter((id) => id !== s.track && all.has(id)).map((id) => { const x = all.get(id); return row(id, { title: x.title, by: x.artist, art: x.art }, () => music.play(a.tracks, a.tracks.indexOf(id), now.of)); })) : [];
    return rest.length > 0 && part("album", { name: `More from ${a.title}`, to: now.of.to }, rest);
  }
  // more by who made it: other albums of the library, other records of the catalogue
  function maker() {
    const { by } = now;
    if (!by) return null;
    const r = status().podcast?.record;
    const cards = r ? (known.others ?? []).filter((x) => x.id !== r.id).slice(0, 6).map(music.recordCard)
      : library().albums.filter((a) => a.artist === by.name && a.id !== now.of?.to.id).slice(0, 6).map(music.albumCard);
    return cards.length > 0 && part("maker", { name: `More by ${by.name}`, to: by.to }, cards, "mu-hubcards");
  }

  function draw() {
    if (!box || box.hidden || !now || !status()) return;
    const { cur, by, of, from, at } = now, s = status();
    const named = (s.podcast?.feed ? by : of)?.name ?? cur?.title ?? ""; // the initials of a song without a picture, as in the bar
    const after = next(), more = [after.length > 0 && part("next", "Next", after), chapters(), lyrics(), album(after), maker()].filter(Boolean);
    fill(box, [
      { name: "top", draw: () => el("div", { className: "mu-hubtop" }, round("Close the player", "down", music.close, "mu-down"), el("span", { className: "mu-hubfrom" })),
        again: (n) => fill(n.lastChild, [from && { name: "from", of: from, draw: () => el("span", {}, "Playing from ", lead(from, "from")) }]) },
      { name: "all", draw: () => el("div", { className: "mu-hubin" }, el("div", { className: "mu-hubwhat" }), el("div", { className: "mu-hubmore" })), again: (n) => {
        n.classList.toggle("alone", !more.length);
        fill(n.firstChild, [
          { name: "cover", of: [cur?.art ?? null, cur?.art ? "" : named, at], draw: () => { const pic = cover(named, cur?.art ?? null); return at
            ? el("button", { type: "button", className: "mu-hubcover", ariaLabel: `Open ${at.name}`, onclick: () => music.open(at.to) }, pic) // the picture itself, not a button's look
            : el("div", { className: "mu-hubcover" }, pic); } },
          { name: "names", of: [cur?.title, cur?.artist, by, of, at, s.track], draw: () => el("div", { className: "mu-hubnames" },
            el("div", {}, el("h1", {}, at && cur ? lead({ name: cur.title, to: at.to }, "title") : cur?.title ?? "A song no longer in your music"),
              by?.name ? lead(by, "by") : cur?.artist ? el("span", { text: cur.artist }) : null, of ? lead(of, "of") : null),
            (s.podcast ? s.podcast.record?.song : cur) ? round("Add this song to a playlist", "plus", (e) => music.keep(e.currentTarget)) : null) },
          known.found?.licence && { name: "source", of: [known.found.licence, known.found.link], draw: () => el("p", { className: "mu-from", text: `${known.found.licence} · ${known.found.link.replace(/^https:\/\//, "")}` }) }]);
        fill(n.lastChild, more);
      } }]);
    tick(true);
  }

  // the line that is sung now, kept in sight unless the person scrolls there
  function tick(first) {
    const parts = box?.querySelector(".mu-chapters")?.lastChild;
    if (parts && !box.hidden) { const all = [...parts.children], in_ = all.findLast((n) => n.__ms <= Number(status()?.ms ?? 0)); for (const n of all) n.classList.toggle("now", n === in_); }
    const list = box?.querySelector(".mu-hublyrics")?.lastChild;
    if (!list || box.hidden) return;
    const ms = Number(status()?.ms ?? 0), lines = [...list.children], at = lines.findLastIndex((p) => p.__ms !== null && p.__ms <= ms);
    if (!first && list.__at === at) return;
    list.__at = at;
    lines.forEach((p, i) => { p.className = i === at ? "now" : i < at ? "past" : ""; });
    if (at >= 0 && !list.matches(":hover")) list.scrollTop = lines[at].offsetTop - list.clientHeight / 2 + lines[at].offsetHeight / 2;
  }

  return {
    // `what`: { cur, by, of, from, at }, as the bar has it; null: shut
    show(into, what) {
      box = into;
      now = what;
      box.hidden = !what;
      if (!what) return box.replaceChildren();
      learn();
      draw();
    },
    tick: () => tick(false),
    forget() { box = now = known = null; queued = {}; },
  };
}

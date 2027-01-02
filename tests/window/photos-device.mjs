// A made-up device for Photos' screens in a real window: a library that
// answers as photos.rs does and can be changed, and pictures drawn in the
// page. Everything is worked out from numbers, so each run is the same.
//   DEVICE({ photos, years, people })  the script of a page (corner.mjs, page)
//   series: [[first, how many]]  shots of one moment, by their place in the library
// window.__dev in the page: the photos, and every request asked of it.
export const DEVICE = (opts = {}) => `(${device})(${JSON.stringify(opts)});`;

function device({ photos = 3000, years = 6, last = "2026-12-26", phone = false, backup = null, empty = false, slow = 0, org = false, unsure = false, series = [], people = false }) {
  if (phone) Object.defineProperty(navigator, "userAgent", { value: "Mozilla/5.0 (Linux; Android 15) Chrome/140 Mobile" });
  let seed = 11;
  const next = () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
  const hex = (n, w) => n.toString(16).padStart(w, "0");
  const end = Date.parse(`${last}T00:00:00Z`) / 86400000, span = years * 365;
  const TOWNS = ["New York", "Boston", "Lisbon", "Reykjavik", null], AT = { "New York": [40.71, -74], Boston: [42.36, -71.06], Lisbon: [38.72, -9.14], Reykjavik: [64.15, -21.94] };
  // days with photos, newest first: most with a few, some with many
  const all = [];
  const days = Math.min(span, Math.max(1, Math.round(photos / 7)));
  let day = end;
  for (let d = 0; all.length < photos && !empty; d++) {
    const left = photos - all.length, few = next();
    const n = d >= days - 1 ? left : Math.min(left, few < 0.55 ? 1 + Math.floor(next() * 4) : few < 0.9 ? 5 + Math.floor(next() * 9) : 15 + Math.floor(next() * 25));
    const town = TOWNS[Math.floor(next() * TOWNS.length)];
    for (let i = 0; i < n; i++) {
      const k = all.length, media = k % 23 === 7 ? 1 : 0;
      all.push({ id: hex(k + 1, 16) + hex((k * 2654435761) >>> 0, 48), taken: day * 86400 + 20 * 3600 - Math.floor((i * 12 * 3600) / n), offset: 0, w: k % 5 ? 4000 : 3000, h: k % 5 ? 3000 : 4000,
        media, duration: media ? 42000 + k : 0, tile: true, favourite: k % 9 === 4, hidden: false, trashed: k % 97 === 50 ? 1 : null, town, name: `IMG_${hex(k, 4)}.JPG`, caption: null });
    }
    day -= Math.max(1, Math.round(next() * 2 * (span / days)));
  }
  // some whose day is not known: two of the first month, two of a year, one of a decade
  if (unsure) {
    const ym = (e) => new Date(e.taken * 1000).toISOString().slice(0, 7), first = all.filter((e) => ym(e) === ym(all[0]) && !e.trashed).slice(-2);
    for (const e of first) Object.assign(e, { sure: 2, taken: Date.parse(`${ym(e)}-01T00:00:00Z`) / 1000, trashed: null });
    for (const [year, sure] of [["1974", 4], ["1974", 5], ["1970", 6]]) { const k = all.length; all.push({ ...all[0], id: hex(k + 1, 16) + hex((k * 2654435761) >>> 0, 48), taken: Date.parse(`${year}-01-01T00:00:00Z`) / 1000, sure, town: null }); }
  }
  const byId = new Map(all.map((e) => [e.id, e]));
  const albums = empty ? [] : [{ id: hex(1, 32), name: "Iceland", items: all.slice(40, 90).map((e) => e.id) }, { id: hex(2, 32), name: "Grandma 90", items: all.slice(120, 140).map((e) => e.id) }];
  const shared = empty ? [] : [{ album: hex(9, 32), name: "Lake house", count: 1, org: "o1", orgName: "Our family", canAdd: true, entries: [] }];
  // made-up people, each in some of the photos; who was given a name has one
  const HAIR = ["#2b1a12", "#6b4423", "#111", "#c9a25a", "#8a8a8a", "#4a2c1a", "#a33c1d"], SKIN = ["#f0c8a8", "#8d5a3c", "#5a3825", "#e8b48c", "#c68e66", "#f3d5bd", "#a9714b"];
  const who = people ? ["Ada", "", "Bo", "", "Cy", "", ""].map((name, n) => ({ key: hex(700 + n, 32), name, n, hidden: false, photos: all.filter((e, k) => !e.media && (k + n * 3) % (4 + n) === 0).map((e) => e.id) })) : [];
  const placed = (id, p) => { const k = parseInt(id.slice(0, 16), 16), at = who.filter((x) => x.photos.includes(id)).indexOf(p); return { x: 0.08 + at * 0.2 + (k % 5) * 0.01, y: 0.3 + (k % 3) * 0.06, w: 0.12, h: 0.16 }; };
  let pairs = people ? [[0, 5], [1, 6], [2, 3]].map((p) => p.map((n) => who[n].key)) : [];
  const model = { on: people, looks: true, own: !phone, chosen: "a1", here: false, seen: 0, of: 3000, getting: { got: 120e6, size: 268e6 }, wifi: false, failed: null,
    models: [{ id: "a1", name: "AuraFace", size: 260694151 }, { id: "b2", name: "SFace", size: 38696353 }] };
  const dev = (window.__dev = { like: {}, looked: { on: false }, model, who, all, byId, albums, shared, asked: [], fail: null, searches: {}, backup, importing: null, today: last });
  const monthOf = (e) => { const d = new Date((e.taken + e.offset * 60) * 1000); return d.getUTCFullYear() * 100 + (e.sure === 6 ? 50 : e.sure > 3 ? 0 : d.getUTCMonth() + 1); };
  const dayOf = (e) => e.sure > 1 ? 0 : new Date((e.taken + e.offset * 60) * 1000).getUTCDate();
  const SHOWN = { timeline: (e) => !e.hidden && !e.trashed && !e.archived, archive: (e) => e.archived && !e.hidden && !e.trashed, favourites: (e) => e.favourite && !e.hidden && !e.trashed, hidden: (e) => e.hidden && !e.trashed, hiddenTrash: (e) => e.hidden && e.trashed, trash: (e) => e.trashed && !e.hidden };
  // what shows as one: { top, ids }, and only of those in the timeline
  const groups = (dev.groups = series.map(([at, n]) => ({ top: all[at].id, ids: all.slice(at, at + n).map((e) => e.id).reverse() })));
  const shows = (g) => (SHOWN.timeline(byId.get(g.top)) ? g.ids.filter((i) => SHOWN.timeline(byId.get(i))) : []);
  const under = (e) => groups.some((g) => g.top !== e.id && shows(g).length > 1 && shows(g).includes(e.id));
  const told = () => { listed = new Map(); setTimeout(() => window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["photos"] } }))); };
  let listed = new Map();
  const list = (view) => {
    if (!listed.has(view)) listed.set(view, view.startsWith("search/") ? all.filter((e) => !e.hidden && !e.trashed && (dev.searches[view.slice(7)] ?? (() => false))(e)) : view.startsWith("person/") ? all.filter((e) => SHOWN.timeline(e) && person(view.slice(7))?.photos.includes(e.id)) : (view === "timeline" ? all.filter((e) => SHOWN.timeline(e) && !under(e)) : all.filter(SHOWN[view])));
    return listed.get(view);
  };
  const given = (e) => ({ id: e.id, sure: e.sure ?? 0, taken: e.taken, offset: e.offset, w: e.w, h: e.h, media: e.media, duration: e.duration, tile: e.tile, flags: (e.favourite ? 1 : 0) | (e.hidden ? 2 : 0) | (e.archived ? 16 : 0), edit: null, left: e.trashed ? 12 : null });
  const summary = (view) => {
    const out = [];
    for (const e of list(view)) {
      const m = monthOf(e), d = dayOf(e);
      if (out.at(-1)?.month !== m) out.push({ month: m, count: 0, days: [] });
      const at = out.at(-1);
      at.count++;
      at.under = (at.under ?? 0) + Math.max(0, (of_(view, e).of?.length ?? 1) - 1);
      if (at.days.at(-1)?.[0] !== d) at.days.push([d, 0]);
      at.days.at(-1)[1]++;
    }
    // (what only looks like the words, as photos.rs gives it: a month of no number)
    if (alike(view).length) out.push({ month: 0, count: alike(view).length, days: [[0, alike(view).length]] });
    return out;
  };
  const of_ = (view, e) => { const g = view === "timeline" && groups.find((x) => x.top === e.id); return g && shows(g).length > 1 ? { of: shows(g) } : {}; };
  const alike = (view) => (view.startsWith("search/") && dev.like[view.slice(7)] || []).map((n) => all[n]).filter((e) => SHOWN.timeline(e) && !list(view).includes(e));
  const month = (view, m) => m === 0 ? alike(view).map(given) : list(view).filter((e) => monthOf(e) === m).map((e) => ({ ...given(e), ...of_(view, e) }));
  const DO = { favourite: (e, on) => { const was = e.favourite; e.favourite = on; return was !== on; }, hide: (e, on) => { const was = e.hidden; e.hidden = on; return was !== on; }, archive: (e, on) => { const was = Boolean(e.archived); e.archived = on; return was !== on; },
    trash: (e) => { const was = e.trashed; e.trashed ??= 1; return !was; }, restore: (e) => { const was = e.trashed; e.trashed = null; return Boolean(was); } };
  const changed = (dev.changed = (r) => { listed = new Map(); return r; });
  const undos = new Map();
  let words = 0;
  const person = (key) => who.find((p) => p.key === key);
  const shown = (p) => ({ key: p.key, name: p.name, count: p.photos.length, cover: { photo: p.cover ?? p.photos[0], place: placed(p.cover ?? p.photos[0], p) }, hidden: p.hidden });
  const joins = new Map();
  const answers = {
    memoriesAway: () => [],
    peopleModel: () => model,
    peopleModelChoose: (a) => Object.assign(model, { chosen: a.model, here: true, getting: null, seen: 1200 }),
    peopleModelGive: () => { model.models.push({ id: "c3", name: "my faces.onnx", own: true }); return Object.assign(model, { chosen: "c3", here: true, getting: null, seen: 3000 }); },
    switches: () => [{ key: "people", name: "People", on: people }, { key: "looks", name: "Search by what is in a photo", on: dev.looked.on }],
    switch: (a) => { if (a.key === "looks") dev.looked.on = a.on; return answers.switches(); },
    looked: () => dev.looked,
    people: (a) => ({ people: who.filter((p) => p.photos.length && p.hidden === Boolean(a.hidden)).sort((x, y) => Boolean(y.name) - Boolean(x.name) || y.photos.length - x.photos.length).map(shown), questions: answers.peopleSame().length, hidden: who.filter((p) => p.hidden).length }),
    person: (a) => { const p = person(a.key); if (!p?.photos.length) throw new Error("nobody is here any more"); return shown(p); },
    peopleIn: (a) => who.filter((p) => !p.hidden && p.photos.includes(a.id)).map((p) => ({ ...shown(p), cover: { photo: a.id, place: placed(a.id, p) } })),
    peopleSame: () => pairs.map((p) => p.map(person)).filter((p) => p.every((x) => x.photos.length && !x.hidden)).map(([x, y]) => ({ one: shown(x), two: shown(y) })),
    personName: (a) => { const o = who.find((p) => p.key !== a.key && p.photos.length && p.name.toLowerCase() === a.name.toLowerCase()); if (o && !a.other) return { same: o.key }; person(a.key).name = a.name; return { key: a.key }; },
    personHide: (a) => { person(a.key).hidden = a.on; return { key: a.key }; },
    personCover: (a) => { person(a.key).cover = a.id; return { key: a.key }; },
    personNot: (a) => { const p = person(a.key); p.photos = p.photos.filter((i) => !a.ids.includes(i)); let to = person(a.to); if (a.name) who.push(to = { key: hex(800 + who.length, 32), name: a.name, n: p.n, hidden: false, photos: [] }); to?.photos.push(...a.ids); return changed({ key: a.key, to: to?.key }); },
    personSame: (a) => { const joined = [], asked = pairs; pairs = pairs.filter((p) => !a.pairs.some((q) => String(p) === String(q)));
      if (a.same) for (const [x, y] of a.pairs.map((p) => p.map(person))) { const [stays, goes] = !x.name && y.name ? [y, x] : [x, y]; joins.set(goes.key, [stays, stays.photos, goes.photos, asked]); stays.photos = [...new Set([...stays.photos, ...goes.photos])]; goes.photos = []; joined.push({ key: stays.key, was: goes.key }); }
      return changed({ joined }); },
    personUnjoin: (a) => { for (const w of a.was) { const [stays, had, back, asked] = joins.get(w); stays.photos = had; person(w).photos = back; pairs = asked; } return changed({ ok: true }); },
    session: () => ({ token: "t" }),
    open: (a) => { const s = summary(a.view); return { token: "t", summary: s, first: s.length ? { month: s[0].month, entries: month(a.view, s[0].month) } : null, suggest: [] }; },
    dayTowns: (a) => { const by = new Map(); for (const e of list(a.view)) if (e.town) { const d = new Date((e.taken + (e.offset ?? 0) * 60) * 1000); by.set(`${monthOf(e)}/${d.getUTCDate()}`, [monthOf(e), d.getUTCDate(), e.town]); } return [...by.values()]; },
    summary: (a) => summary(a.view),
    month: (a) => month(a.view, a.month),
    importState: () => dev.importing ?? { running: false, folders: [], failures: [], total: 0, done: 0, stage: "", failed: 0 },
    addedLater: () => [],
    trashKept: () => ({ days: 30 }),
    backupView: () => dev.backup ?? (phone ? { on: false, allowed: "none", folders: [], total: 0, there: 0 } : { folders: [] }),
    backupSet: (a) => { dev.backup = { phone: true, on: true, allowed: "all", wifi: true, charging: false, total: 1210, there: 840, running: true, folders: [{ at: 1, name: "Camera", on: true, count: 1210 }], ...dev.backup, ...(a.on === undefined ? {} : { on: a.on }) }; return dev.backup; },
    backupAdd: () => { dev.backup = { folders: [{ at: 0, name: "Pictures" }], running: true, done: 3, total: 40 }; return dev.backup; },
    trashDays: (a) => { dev.keeps = a.days; return { ok: true }; },
    add: () => [],
    albums: () => albums.map((a) => ({ id: a.id, name: a.name, count: a.items.length, cover: a.items[0] ?? null, items: a.items, from: byId.get(a.items.at(-1))?.taken, to: byId.get(a.items[0])?.taken })),
    album: (a) => { const x = albums.find((y) => y.id === a.album); return { id: x.id, name: x.name, about: "", cover: x.items[0], chosen: true, manual: false, entries: x.items.map((i) => ({ ...given(byId.get(i)), month: monthOf(byId.get(i)) })) }; },
    albumNew: (a) => { albums.unshift({ id: a.album, name: a.name, items: [] }); return { ok: true }; },
    albumAdd: (a) => { const x = albums.find((y) => y.id === a.album); for (const i of a.ids) if (!x.items.includes(i)) x.items.push(i); return { ok: true }; },
    albumRemove: (a) => { const x = albums.find((y) => y.id === a.album); x.items = x.items.filter((i) => !a.ids.includes(i)); return { ok: true }; },
    albumDiscard: (a) => { const i = albums.findIndex((y) => y.id === a.album); const gone = !albums[i].items.length; if (gone) albums.splice(i, 1); return { discarded: gone }; },
    sharedList: () => shared, sharedRefresh: () => shared,
    sharedOpen: (a) => shared.find((s) => s.album === a.album),
    sharedNew: (a) => { const s = { album: hex(50 + shared.length, 32), name: a.name, count: 0, org: a.org, orgName: "Our family", canAdd: true, entries: [] }; shared.push(s); return s; },
    sharedAdd: (a) => { const s = shared.find((x) => x.album === a.album); for (const id of a.ids) if (!s.entries.some((e) => e.id === id)) s.entries.push({ id, by: "you", taken: byId.get(id).taken }); s.count = s.entries.length; return s; },
    sharedRemove: (a) => { const s = shared.find((x) => x.album === a.album); s.entries = s.entries.filter((e) => !a.ids.includes(e.id)); s.count = s.entries.length; return s; },
    sharedFamily: () => { throw new Error("no family"); },
    details: (a) => { const e = byId.get(a.id); return { ...given(e), name: e.name, caption: e.caption, camera: "NIKON Z 50", bytes: 8300000, width: e.w, height: e.h, place: e.town ? { lat: 40.71, lon: -74 } : null, near: e.town }; },
    caption: (a) => { byId.get(a.id).caption = a.text; return { ok: true }; },
    shot: () => ({ exposure: 0.008, aperture: 6.3, iso: 400, focal: 35, lens: "NIKKOR Z 24-70mm" }),
    deep: (a) => ({ width: byId.get(a.id).w, height: byId.get(a.id).h }),
    download: () => ({ saved: true, count: 1 }), downloadState: () => ({ running: false, total: 2, done: 2, saved: 2, failed: [] }),
    many: (a) => {
      const did = a.ids.filter((i) => DO[a.what](byId.get(i), a.on ?? true)), BACK = { trash: ["restore"], restore: ["trash"] }[a.what] ?? [a.what, !(a.on ?? true)];
      const word = a.with ?? (did.length ? `w${++words}` : null);
      if (word) undos.set(word, { back: BACK, ids: [...(undos.get(word)?.ids ?? []), ...did] });
      return changed({ changed: did, error: null, undo: word });
    },
    undo: (a) => { const { back: [what, on = true], ids } = undos.get(a.of); undos.delete(a.of); return changed({ changed: ids.filter((i) => DO[what](byId.get(i), on)), error: null, undo: null }); },
    series: (a) => { const g = groups.find((x) => shows(x).includes(a.id)); return g ? { top: g.top, entries: shows(g).map((i) => given(byId.get(i))) } : null; },
    // (here the groups themselves are what is put back)
    stand: (a) => {
      const was = JSON.parse(JSON.stringify(groups)), drop = (ids) => { for (const g of groups) { g.ids = g.ids.filter((i) => !ids.includes(i)); if (!g.ids.includes(g.top)) g.top = g.ids[0]; } };
      if (a.to === "as") groups.splice(0, groups.length, ...a.was);
      if (a.to === "top") groups.find((g) => g.ids.includes(a.ids[0])).top = a.ids[0];
      if (a.to === "out") drop(a.ids);
      if (a.to === "together") { drop(a.ids); groups.push({ top: a.ids[0], ids: [...a.ids] }); }
      for (let i = groups.length; i--;) if (groups[i].ids.length < 2) groups.splice(i, 1);
      told();
      return { was };
    },
    // the editor's looks: a few, each small picture in a colour of its own; one
    // look on many photos makes a copy of each
    filters: async (a) => {
      const looks = ["Clear", "Bright", "Warm", "Cool", "Land", "Film", "Faded", "Golden", "Teal", "Slide", "Mono", "Noir"].map((name) => ({ name, draws: true })), said = { own: [{ id: "l1", name: "Beach day", draws: true }], looks };
      if (a.ask) return { recipe: { ...a.recipe, tools: { ...a.recipe.tools, look: { v: 1, name: a.ask.look.name, strength: 100 } } } };
      if (a.side) {
        const c = new OffscreenCanvas(14 * a.side, a.side), g = c.getContext("2d");
        for (let i = 0; i < 14; i++) { g.filter = `hue-rotate(${i * 25}deg)`; g.drawImage(drawn(a.side, a.side, 3), i * a.side, 0); }
        const bytes = new Uint8Array(await (await c.convertToBlob({ type: "image/jpeg" })).arrayBuffer());
        return { ...said, at: null, sheet: btoa(String.fromCharCode(...bytes)) };
      }
      if (!a.many) return said;
      const made = a.many.map((i) => { const e = { ...byId.get(i), id: i.slice(0, 24) + hex(all.length, 40), look: a.look }; all.push(e); byId.set(e.id, e); return e.id; }), word = a.with ?? `w${++words}`;
      undos.set(word, { back: ["trash"], ids: [...(undos.get(word)?.ids ?? []), ...made] });
      return changed({ changed: made, error: null, undo: word });
    },
    // one photo's edit on others: a copy of each
    like: (a) => {
      if (a.id) return { recipe: { tools: byId.get(a.id).edit ? { exposure: { v: 1, amount: 1 } } : {} }, left: [] };
      const made = a.many.map((i) => { const e = { ...byId.get(i), id: i.slice(0, 24) + hex(all.length, 40), tools: a.recipe.tools }; all.push(e); byId.set(e.id, e); return e.id; }), word = a.with ?? `w${++words}`;
      undos.set(word, { back: ["trash"], ids: [...(undos.get(word)?.ids ?? []), ...made] });
      return changed({ changed: made, error: null, undo: word });
    },
    // the editor: nothing saved yet, each answer a picture, a few sums made up
    edits: () => ({ edits: null, made: null, apart: [], draft: null, albums: [] }),
    look: (a) => ({ n: a.recipe ? 1 : 0 }),
    graph: () => ({ levels: Array.from({ length: 4 }, (_, k) => Array.from({ length: 256 }, (_, i) => Math.round(900 * Math.sin((i + 20 * k) / 81) ** 2))), lost: { dark: 0, bright: 2.4 } }),
    auto: (a) => ({ exposure: 0.4 * a.much / 100, shadows: Math.round(20 * a.much / 100) }),
    crop: (a) => ({ recipe: a.crop.auto ? { ...a.recipe, straighten: 1.5 } : { ...a.recipe, tools: { ...a.recipe.tools, perspective: { v: 1, vertical: 4, horizontal: 0, guides: a.crop.guides } } }, did: { clear: { straighten: true, perspective: true } } }),
    textLayer: (a) => { const [width, height] = [Math.round(0.5 * a.px * a.text.length), Math.round(a.px)]; return { width, height, left: Math.round(a.x), top: Math.round(a.y - 0.8 * a.px), renderUs: 900, cover: btoa("\xff".repeat(width * height)) }; },
    // a film of 10 s that can begin at each whole second
    trim: (a) => (a.to === undefined ? { duration: 10000, starts: Array.from({ length: 10 }, (_, i) => i * 1000) } : { id: a.id }),
    colours: () => ({ saved: [], recent: [] }), colourUsed: (a) => ({ saved: [], recent: [a.color] }),
    copy: (a) => { const e = { ...byId.get(a.id), id: a.id.slice(0, 24) + hex(all.length, 40), recipe: a.recipe }; all.push(e); byId.set(e.id, e); return { id: e.id, edit: 1 }; },
    places: () => all.filter((e) => e.town && !e.trashed && !e.hidden).map((e, i) => [e.id, AT[e.town][0] + (i % 7) / 500, AT[e.town][1] + (i % 5) / 500, e.taken, monthOf(e), null]), mapStatus: () => ({ planet: false }), emptyTrash: () => changed({ gone: 0 }), openHidden: () => ({ ok: true }), closeHidden: () => ({ ok: true }),
  };
  for (const what of Object.keys(DO)) answers[what] = (a) => { DO[what](byId.get(a.id), a.on ?? true); return changed({ ok: true }); };
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: async (name, args) => {
    if (name === "status") return { setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["photos"], settings: {}, canScan: phone, organisations: org };
    if (name === "org" && args.action?.do === "spaces") return { current: "", spaces: [{ id: "", title: "ann", sections: ["photos"] }, ...(org ? [{ id: "o1", title: "Our family", sections: ["photos"] }] : [])] };
    if (name === "org") return org ? [{ id: "o1", org: "o1", title: "Our family", sections: ["photos"], people: 4 }] : [];
    if (name !== "photos") return new Promise(() => {});
    const a = args.action;
    dev.asked.push(a);
    if (dev.slow) await new Promise((r) => setTimeout(r, dev.slow));
    if (slow) await new Promise((r) => setTimeout(r, slow));
    if (dev.fail === a.do || (a.do === "many" && dev.fail === a.what)) throw new Error("The device did not answer");
    return answers[a.do] ? answers[a.do](a) : { ok: true };
  } } };

  // the pictures: hills under a sky, a sun, now and then water
  const drawn = (w, h, k) => {
    const c = new OffscreenCanvas(w, h), g = c.getContext("2d"), hue = (k * 47) % 360, low = k % 3;
    const sky = g.createLinearGradient(0, 0, 0, h * 0.7);
    sky.addColorStop(0, `hsl(${200 + (hue % 40)} 60% ${35 + low * 15}%)`);
    sky.addColorStop(1, `hsl(${(hue % 60) + 10} 75% 78%)`);
    g.fillStyle = sky; g.fillRect(0, 0, w, h);
    g.fillStyle = "#fff6d8"; g.beginPath(); g.arc(w * (0.2 + (k % 7) / 10), h * 0.32, Math.min(w, h) * 0.07, 0, 7); g.fill();
    for (let i = 0; i < 3; i++) {
      g.fillStyle = `hsl(${(hue + i * 24) % 360} ${35 + i * 6}% ${46 - i * 13}%)`;
      g.beginPath(); g.moveTo(0, h);
      for (let x = 0; x <= 12; x++) g.lineTo((x / 12) * w, h * (0.56 + i * 0.13 + 0.07 * Math.sin(x * (0.7 + (k % 5) * 0.2) + i * 2 + k)));
      g.lineTo(w, h); g.fill();
    }
    return c;
  };
  // and who is in it: a head with hair, eyes and a mouth
  const peopled = (c, id) => {
    const g = c.getContext("2d");
    for (const p of who.filter((x) => x.photos.includes(id))) {
      const at = placed(id, p), w = at.w * c.width, h = at.h * c.height, x = at.x * c.width + w / 2, y = at.y * c.height + h / 2;
      const round = (fill, dx, dy, rx, ry) => { g.fillStyle = fill; g.beginPath(); g.ellipse(x + dx * w, y + dy * h, rx * w, ry * h, 0, 0, 7); g.fill(); };
      round(`hsl(${p.n * 50} 45% 45%)`, 0, 1.25, 0.9, 0.7); round(HAIR[p.n], 0, -0.1, 0.56, 0.58); round(SKIN[p.n], 0, 0.06, 0.45, 0.5);
      for (const s of [-1, 1]) round("#222", s * 0.17, 0, 0.05, 0.05);
      round("#a33", 0, 0.28, 0.13, 0.04);
    }
    return c;
  };
  const KINDS = 40, tiles = [], jpeg = (c) => c.convertToBlob({ type: "image/jpeg", quality: 0.85 });
  const tile = (k) => (tiles[k % KINDS] ??= jpeg(drawn(256, 192, k % KINDS)));
  dev.ready = Promise.all(Array.from({ length: KINDS }, (_, k) => tile(k)));
  const of = (id) => parseInt(id.slice(0, 16), 16) - 1;
  const src = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  const made = new Map();
  Object.defineProperty(HTMLImageElement.prototype, "src", { ...src, set(url) {
    const at = /\/(?:v\/(\d+)x(\d+)|s|g2?|l\/\d+)\/([0-9a-f]{64})/.exec(url);
    if (!at) return src.set.call(this, url);
    if (at[1]) (dev.views ??= []).push(`${at[1]}x${at[2]}`);
    const e = byId.get(at[3]), k = at[1] ? Math.min(at[1] / e.w, at[2] / e.h) : 0.1;
    // drawn once for each size: it is the stand-in's work and not the page's
    const w = Math.round(e.w * k), h = Math.round(e.h * k), kind = of(at[3]) % KINDS, key = `${w}x${h}/${people ? at[3] : kind}`;
    if (!made.has(key)) {
      const c = document.createElement("canvas"), t0 = performance.now();
      c.width = w; c.height = h;
      c.getContext("2d").drawImage(drawn(w, h, kind), 0, 0);
      if (people) peopled(c, at[3]);
      made.set(key, c.toDataURL("image/jpeg", 0.85));
      dev.drawing = (dev.drawing ?? 0) + performance.now() - t0;
    }
    src.set.call(this, made.get(key));
  } });
  let sheet = null;
  const real = window.fetch;
  window.fetch = async (url, o) => {
    const u = String(url);
    if (!u.includes("/photo/")) return real(url, o);
    const [, , , kind, ...rest] = new URL(u, location.href).pathname.split("/");
    if (kind === "gl") {
      const s = summary(rest[0]), n = s.reduce((a, m) => a + m.count, 0), b = new Uint8Array(4 + 8 * s.length + n * 49).fill(120), v = new DataView(b.buffer);
      v.setUint32(0, s.length, true);
      s.forEach((m, i) => { v.setUint32(4 + 8 * i, m.month, true); v.setUint32(8 + 8 * i, m.count, true); });
      for (let i = 4 + 8 * s.length; i < b.length; i += 49) b[i] = 1;
      return new Response(b);
    }
    if (kind === "gs") return new Response(await (sheet ??= jpeg(drawn(768, 1920, 3))));
    if (dev.fail === "tiles") return new Response("", { status: 503 });
    if (people) return new Response(await jpeg(peopled(drawn(256, 192, of(rest.at(-1)) % KINDS), rest.at(-1))));
    return new Response(await tile(of(rest.at(-1))));
  };
}

// The person's playlists and the folders they are in (docs/design/music.md,
// The screens): what `+`, a playlist's page and a song's row offer. A change
// is on the page at once and then kept (`change` in music.js).
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import { toast } from "../../app.js";
import * as here from "../../here.js";

const byName = (a, b) => a.name.localeCompare(b.name);
const MOST = 100; // letters of a name

// `library()` as it is now; `change(op, here)` keeps an op, `here` being the
// library with it done; `menu(button, items)`; `show(view)`; `trash(song)`, where `trashes(song)`; Keep on this device where `keeps(song)`; `radio(song)`
// `queueing(what, name)`: a menu's ways to put songs in the queue
export function playlists({ library, change, menu, show, trash, trashes, keeps, radio, queueing, linkable, copyLink }) {
  // a name asked for; `keep(name)` once there is one
  function ask(title, yes, value, keep) {
    const f = el("c-field", { label: "Name", value });
    const go = el("c-button", { label: yes, onclick: () => form.requestSubmit() });
    const form = el("form", { id: "mu-naming", onsubmit: (e) => {
      e.preventDefault();
      const name = f.value.trim().slice(0, MOST);
      if (!name) return f.focus();
      p.close();
      keep(name);
    } }, f);
    const p = popup({ title, className: "small", body: form, foot: [el("c-button", { variant: "quiet", label: "Cancel", onclick: () => p.close() }), go] });
    f.focus();
    f.input?.select();
  }

  // songs of the catalogues' records a list now names: the library knows them from here on
  const know = (free, here) => (l, id) => { const n = here(l, id); return free.length ? { ...n, free: [...n.free.filter((x) => !free.some((f) => f.id === x.id)), ...free] } : n; };
  const edit = (id, with_) => (l) => ({ ...l, playlists: l.playlists.map((p) => (p.id === id ? { ...p, ...with_(p) } : p)) });

  // made, then opened: its id is the app's to give
  function create(tracks = [], folder = null, free = []) {
    ask("New playlist", "Create", "", (name) => change({ op: "new", name, tracks, folder }, know(free, (l, id) => ({ ...l, playlists: [...l.playlists, { id, name, tracks, folder }] })))
      .then((r) => { if (!r) return; if (tracks.length) toast(`Added to ${name}`); else show({ kind: "playlist", id: r.id }); }));
  }
  function createFolder(then) {
    ask("New folder", "Create", "", (name) => change({ op: "newFolder", name }, (l, id) => ({ ...l, folders: [...l.folders, { id, name }] })).then((r) => { if (r) then?.(r.id); }));
  }

  function add(p, tracks, free) {
    change({ op: "add", id: p.id, tracks }, know(free, edit(p.id, (x) => ({ tracks: [...x.tracks, ...tracks] })))).then((r) => { if (r) toast(`Added to ${p.name}`); });
  }
  const addTo = (button, tracks, free = []) => menu(button, [{ label: "New playlist…", onpick: () => create(tracks, null, free) },
    ...[...library().playlists].sort(byName).map((p) => ({ label: p.name, onpick: () => add(p, tracks, free) }))]);

  function place(p, folder) { change({ op: "place", id: p.id, folder }, edit(p.id, () => ({ folder }))); }
  const placeIn = (button, p) => menu(button, [{ label: "New folder…", onpick: () => createFolder((id) => place(p, id)) },
    p.folder ? { label: "No folder", onpick: () => place(p, null) } : null,
    ...[...library().folders].sort(byName).filter((f) => f.id !== p.folder).map((f) => ({ label: f.name, onpick: () => place(p, f.id) }))]);

  return {
    byName,
    fresh: () => create(),
    move: (p, at, to) => change({ op: "move", id: p.id, at, to, song: p.tracks[at] }, edit(p.id, (x) => { const t = [...x.tracks], [one] = t.splice(at, 1); t.splice(to, 0, one); return { tracks: t }; })),
    plus: (button) => menu(button, [{ label: "New playlist", onpick: () => create() }, { label: "New folder", onpick: () => createFolder() }]),
    ofPlaylist: (button, p) => menu(button, [...(p.tracks.length ? queueing({ tracks: p.tracks }, p.name) : []),
      { label: "Rename…", onpick: () => ask("Rename playlist", "Rename", p.name, (name) => change({ op: "rename", id: p.id, name }, edit(p.id, () => ({ name })))) },
      p.tracks.length && linkable() ? { label: "Copy a link to the list", onpick: () => copyLink([`playlist/${p.id}`]) } : null,
      { label: "Move to a folder…", onpick: () => placeIn(button, p) },
      { label: "Delete…", onpick: () => confirmPopup({ title: `Delete ${p.name}?`, text: "Its songs stay in your music.", yes: "Delete", onyes: async () => {
        if (await change({ op: "remove", id: p.id }, (l) => ({ ...l, playlists: l.playlists.filter((x) => x.id !== p.id) }))) show({ kind: "home" });
      } }) }]),
    ofFolder: (button, f) => menu(button, [
      { label: "New playlist here", onpick: () => create([], f.id) },
      { label: "Rename…", onpick: () => ask("Rename folder", "Rename", f.name, (name) => change({ op: "renameFolder", id: f.id, name }, (l) => ({ ...l, folders: l.folders.map((x) => (x.id === f.id ? { ...x, name } : x)) }))) },
      { label: "Remove folder", onpick: () => change({ op: "removeFolder", id: f.id }, (l) => ({ ...l, folders: l.folders.filter((x) => x.id !== f.id), playlists: l.playlists.map((p) => (p.folder === f.id ? { ...p, folder: null } : p)) })) }]),
    // a song's row; in a playlist, `at` is its place there
    ofSong: (button, song, p, at) => menu(button, [...queueing({ tracks: [song] }),
      { label: "Start radio", onpick: () => radio(song) },
      { label: "Add to a playlist…", onpick: () => addTo(button, [song]) },
      p ? { label: "Remove from this playlist", onpick: () => change({ op: "take", id: p.id, at, song }, edit(p.id, (x) => ({ tracks: x.tracks.filter((_, i) => i !== at) }))) } : null,
      // not a catalogue's song, nor one of a family's library
      keeps(song) ? here.item([{ app: "music", id: `t/${song}`, title: library().songs.find((s) => s.id === song)?.title || "A song" }]) : null,
      // a catalogue's song is nobody's to throw away, nor one of a library the person only reads or does not see here
      !trashes(song) ? null : { label: "Move to Trash", onpick: () => trash(song) }]),
    addTo,
  };
}

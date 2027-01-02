// Likes and comments on a photo of a shared album, or on the album itself
// (docs/design/photos-shared-albums.md, Likes and comments). What is pressed or sent is on
// the screen at once; the device sends it on.
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/field.js";
import { invoke, fail, toast, when } from "../../app.js";

// "You", "You and Ann", "You, Ann and 3 others"
export function people(names, most = 3) {
  const all = [...names].sort((a, b) => (b === "You") - (a === "You"));
  const rest = all.length - most;
  const shown = rest > 1 ? all.slice(0, most) : all;
  const last = rest > 1 ? `${rest} others` : shown.length > 1 ? shown.pop() : "";
  return last ? `${shown.join(", ")} and ${last}` : shown.join(", ");
}

const ask = (what, album, on, more) => invoke("photos", { action: { do: what, album, on, ...more } });
/** how many like and comment on each photo: { id: [likes, comments] } */
export const counts = (album) => ask("sharedTalkCounts", album, "");

// `on`: the photo's id, or "" for the album. `changed(now)`: after each
// reading, what is there now
export function talk({ album, on, changed = () => {} }) {
  let now = { likes: [], liked: false, lines: [], say: false };
  let editing = null;
  const heart = el("c-iconbutton", { icon: "heart", label: "Like", onclick: () => press() });
  const who = el("span", { className: "ph-talk-who" });
  const list = el("div", { className: "ph-talk-list" });
  const field = el("c-field", { label: "Comment", bare: true, placeholder: "Write a comment", maxlength: 2000, lines: 1 });
  const post = el("c-button", { label: "Send", onclick: () => send() });
  const write = el("div", { className: "ph-talk-write", hidden: true }, field, post);
  const root = el("section", { className: "ph-talk", ariaLabel: "Likes and comments" }, el("div", { className: "ph-talk-likes" }, heart, who), list, write);

  const took = (r) => {
    now = r;
    if (r.unsaid) toast("You can no longer comment in this album", "error");
    draw();
    changed(now);
  };
  const act = (what, more) => ask("sharedTalkDo", album, on, { act: what, ...more }).then((r) => { took(r); return true; }, (e) => { fail(e); draw(); return false; });
  const press = () => {
    if (!now.say) return;
    const yes = !now.liked;
    heart.pressed = yes;
    act("like", { yes });
  };
  async function send() {
    const text = field.value.trim();
    if (!text || post.busy) return;
    post.busy = true;
    // what was typed stays until the device has it
    if (await act("say", { text })) field.value = "";
    post.busy = false;
  }
  // Enter sends, and Shift and Enter begin a line; the viewer's keys are not
  // the words'
  const typed = (go, leave) => (e) => {
    e.stopPropagation();
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); go(); }
    if (e.key === "Escape") { e.preventDefault(); leave(); }
  };
  field.addEventListener("keydown", typed(send, () => document.activeElement?.blur()));

  function line(l) {
    const head = el("div", { className: "ph-talk-head" }, el("b", { text: l.name }),
      el("span", { text: [when(l.at), l.edited && "edited", l.waiting && "not sent yet"].filter(Boolean).join(", ") }));
    if (editing === l.id) {
      const words = el("c-field", { label: "Comment", bare: true, maxlength: 2000, lines: 2, value: l.text });
      const leave = () => { editing = null; draw(); };
      const save = async () => { const text = words.value.trim(); if (text && (text === l.text || await act("change", { id: l.id, text }))) leave(); };
      words.addEventListener("keydown", typed(save, leave));
      setTimeout(() => words.focus());
      return el("div", { className: "ph-talk-line" }, head, words, el("div", { className: "ph-talk-write" }, el("c-button", { label: "Save", size: "small", onclick: save }), el("c-button", { label: "Cancel", size: "small", variant: "secondary", onclick: leave })));
    }
    const items = l.mine ? [{ label: "Change", icon: "pen", onpick: () => { editing = l.id; draw(); } }, { label: "Delete", icon: "trash", danger: true, onpick: () => act("back", { id: l.id }) }]
      : [{ label: "Remove", icon: "trash", danger: true, onpick: () => act("out", { id: l.id, by: l.by }) }];
    if (l.remove) {
      const more = el("c-iconbutton", { icon: "more", size: "small", label: "More" });
      head.append(more);
      import("../../kit/menu.js").then(({ menuButton }) => menuButton(more, items), fail);
    }
    return el("div", { className: "ph-talk-line", dataset: { id: l.id } }, head, el("p", { text: l.text }));
  }
  function draw() {
    heart.pressed = now.liked;
    heart.disabled = !now.say;
    const n = now.lines.length;
    who.textContent = [people(now.likes), n && `${n} ${n === 1 ? "comment" : "comments"}`].filter(Boolean).join(" · ");
    // the words being changed are not drawn anew under the person's hands
    if (!editing || !list.querySelector("c-field") || !now.lines.some((l) => l.id === editing)) {
      if (!now.lines.some((l) => l.id === editing)) editing = null;
      list.replaceChildren(...now.lines.map(line));
    }
    write.hidden = !now.say;
  }
  // as it is now; while the person writes, only what is not being written
  const read = () => ask("sharedTalk", album, on).then(took, fail);
  draw();
  read();
  return { root, read, press };
}

// A chat shared with a family or an organisation (docs/design/ai.md, Sharing a
// chat): a copy, an ordinary file of theirs. Who can read it and what is in it
// is said before the press
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { fail, go, toast } from "../../app.js";
import { loadSpaces, pickSpace, spaceList } from "../../space.js";
import { givenOf } from "./project.js";
import { APPS, ai, ask } from "./state.js";

// those that take files from this person (`adds`)
const spaces = () => spaceList().filter((s) => s.id && s.adds && s.sections.includes("files"));
export const canShare = () => spaces().length > 0;

const some = (n, one, more = `${one}s`) => `${n} ${n === 1 ? one : more}`;
const list = (all) => (all.length > 5 ? `${all.slice(0, 5).join(", ")} and ${all.length - 5} more` : all.join(", "));

// the lines that say it all
function said(s) {
  const { messages, files, pictures, from, projects } = s.holds;
  const only = s.readers.filter((n) => !s.change.includes(n));
  const mine = [...from.map((a) => (a === "memory" ? "what is remembered about you" : `your ${APPS[a]?.name ?? a}`)), ...projects.map((p) => givenOf(p))];
  return [
    s.state === "update" ? (s.same ? "The shared copy has everything in this chat." : `Shared on ${new Date(s.at * 1000).toLocaleDateString()}. What came since is not in it yet.`)
      : s.state === "changed" ? "Somebody changed the shared copy, so it stays as it is and a new one is made."
        : s.state === "gone" ? "The shared copy is not there any more, so a new one is made." : null,
    s.change.length ? `Can open and change it: ${s.change.join(", ")}` : null,
    only.length ? `Can only open it: ${only.join(", ")}` : null,
    `Its file: ${s.name}`,
    `In it: ${some(messages, "message")}${files.length ? ` and the words of ${some(files.length, "file")}: ${list(files)}` : ""}`,
    pictures ? `Not in it: ${some(pictures, "picture")}` : null,
    mine.length ? `Answers in it were made from ${mine.length > 1 ? `${mine.slice(0, -1).join(", ")} and ${mine.at(-1)}` : mine[0]}. Read them first.` : null,
    "Later messages are not added by themselves. Who opened it may keep a copy.",
  ].filter(Boolean);
}

export async function shareChat(chat, leaf) {
  await loadSpaces();
  const all = spaces();
  if (!all.length) return;
  const had = ai.opened.get(chat)?.meta.shared?.at(-1)?.space;
  let to = all.find((s) => s.id === had) ?? all[0];
  let see = null, asked = 0;
  const lines = el("div", { className: "ai-share", role: "status" });
  const yes = el("c-button", { label: "Share", size: "small", disabled: true, onclick: async () => {
    yes.disabled = true;
    try {
      const { meta } = await ask({ do: "share", chat, leaf, space: to.id, seen: see.seen });
      const c = ai.opened.get(chat);
      if (c) c.meta = meta;
      pop.close();
      toast(see.state === "update" ? "Shared copy updated" : `Shared with ${to.title}`);
    } catch (e) { fail(e); look(); }
  } });
  const open = el("c-button", { label: "Open in Files", variant: "secondary", size: "small", hidden: true, onclick: async () => {
    pop.close();
    await pickSpace(to.id);
    go("files", { view: "search", query: see.name });
  } });
  const look = async () => {
    const mine = ++asked;
    yes.disabled = true;
    lines.replaceChildren(el("p", { text: "…" }));
    try {
      const s = await ask({ do: "shareSee", chat, leaf, space: to.id });
      if (mine !== asked) return;
      see = s;
      lines.replaceChildren(...said(s).map((text) => el("p", { text })));
      yes.label = s.state === "update" ? "Update the shared copy" : "Share";
      yes.disabled = s.same;
      open.hidden = s.state !== "update";
    } catch (e) { if (mine === asked) lines.replaceChildren(el("c-notice", { tone: "warn", text: String(e?.message ?? e) })); }
  };
  const pick = el("c-select", { label: "Share with", value: to.id, options: all.map((s) => ({ value: s.id, label: s.title })) });
  pick.addEventListener("change", () => { to = all.find((s) => s.id === pick.value); look(); });
  const pop = popup({ title: "Share a copy of this chat", className: "small", body: el("div", { className: "ai-form" }, pick, lines),
    foot: [open, el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: () => pop.close() }), yes] });
  await look();
}

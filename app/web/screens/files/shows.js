// The viewers Files has of its own (kinds.js): each fills `stage` with the
// file `t`, throws or calls `cannot` when it cannot, and may return how it stops
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/code.js";
import { markdown } from "../../kit/markdown.js";
import { invoke } from "../../app.js";
import { languageOf } from "./kinds.js";

async function words({ name, namespace }) {
  const v = await invoke("open_thing", { name, namespace: namespace ?? null });
  if (v.text === null) throw new Error("not text");
  return v.text;
}
export const text = async (stage, t) => { stage.replaceChildren(el("div", { className: "fv-page plain", text: await words(t) })); };
export const code = async (stage, t) => { stage.replaceChildren(el("c-code", { className: "fv-page", text: await words(t), language: languageOf(t.name) })); };
export const markdownText = async (stage, t) => { stage.replaceChildren(el("article", { className: "fv-page md" }, markdown(await words(t)))); };

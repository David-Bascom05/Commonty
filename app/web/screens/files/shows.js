// The viewers Files has of its own (kinds.js): each fills `stage` with the
// file `name`, throws or calls `cannot` when it cannot, and may return how it stops
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/code.js";
import { markdown } from "../../kit/markdown.js";
import { play } from "../photos/video.js";
import { invoke } from "../../app.js";
import { languageOf, pictureUrl, videoUrl } from "./kinds.js";

export async function picture(stage, name) {
  const img = el("img", { src: pictureUrl(name, true), alt: name.slice(name.lastIndexOf("/") + 1), onclick: () => img.classList.toggle("whole") });
  await img.decode();
  stage.replaceChildren(img);
}

export async function video(stage, name, cannot) {
  const source = new MediaSource();
  const v = el("video", { controls: true, autoplay: true, playsInline: true, src: URL.createObjectURL(source) });
  stage.replaceChildren(v);
  return play(v, source, videoUrl(name), cannot);
}

export async function audio(stage, name) {
  const r = await fetch(videoUrl(name));
  if (!r.ok) throw new Error("no sound");
  const src = URL.createObjectURL(await r.blob());
  stage.replaceChildren(el("audio", { controls: true, autoplay: true, src }));
  return () => URL.revokeObjectURL(src);
}

async function words(name) {
  const v = await invoke("open_thing", { name, namespace: null });
  if (v.text === null) throw new Error("not text");
  return v.text;
}
export const text = async (stage, name) => { stage.replaceChildren(el("div", { className: "fv-page plain", text: await words(name) })); };
export const code = async (stage, name) => { stage.replaceChildren(el("c-code", { className: "fv-page", text: await words(name), language: languageOf(name) })); };
export const markdownText = async (stage, name) => { stage.replaceChildren(el("article", { className: "fv-page md" }, markdown(await words(name)))); };

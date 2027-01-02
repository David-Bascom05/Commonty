// How far the look at the library is, in Photos' Settings under what Photos
// does by itself (docs/design/photos-search.md)
"use strict";

import { el } from "../../kit/dom.js";

const percent = (got, all) => `${Math.floor(Math.min(1, got / Math.max(1, all)) * 100)} %`;

/** What the line says of a state (photos_by_look.rs), "" for nothing */
export function told(s) {
  if (!s.on) return "";
  if (!s.looks) return "A computer with Linux or a newer Android phone looks at your photos. This device finds by names, days and places.";
  if (s.getting) return `Downloading the search, ${percent(s.getting.got, s.getting.size)}`;
  if (s.wifi) return "The search waits for Wi-Fi";
  if (s.failed) return s.failed;
  return s.seen < s.of ? `${s.seen.toLocaleString()} of ${s.of.toLocaleString()} photos can be searched by what is in them${s.charge ? ". The rest while the phone charges" : ""}` : "";
}

/** The line, and `read` to ask anew; while there is more to come it asks by itself */
export function lookedAt({ ask, fail }) {
  const line = el("p", { role: "status", className: "ph-looked", hidden: true });
  let later = 0;
  const show = (s) => {
    line.textContent = told(s);
    line.hidden = !line.textContent;
    clearTimeout(later);
    if (s.on && s.looks && (s.getting || s.seen < s.of)) later = setTimeout(() => line.isConnected && read(), s.getting ? 1000 : 10_000);
  };
  const read = () => ask({ do: "looked" }).then(show, fail);
  return { line, read };
}

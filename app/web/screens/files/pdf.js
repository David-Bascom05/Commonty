// A PDF in Files: the shared viewer (shared/pdf/), of the file `t`
"use strict";

import { invoke } from "../../app.js";
import { mountPdf, roomOf } from "../../shared/pdf/pdf.js";
import { base } from "./store.js";

// where the `pdf:` scheme answers on this system (pdf://localhost/ on Linux and Mac, http://pdf.localhost/ on Windows and Android)
function pdfBase() {
  try { return window.__TAURI__.core.convertFileSrc("", "pdf"); } catch { return "pdf://localhost/"; }
}

// called with the box it is shown in and the file, as every viewer of kinds.js
export async function pdf(stage, t) {
  if (t.namespace) throw new Error("only one's own"); // a shared space's file has no viewer yet
  const session = await invoke("open_pdf", { name: t.name, room: roomOf(stage) });
  const shown = mountPdf(stage, {
    arrange: !t.page, session, title: base(t.name),
    call: (action) => invoke("pdf", { action }),
    begunUrl: `${pdfBase()}${session}/begun`,
    tileUrl: (s, page, scale) => `${pdfBase()}${s}/${page}/${scale}`,
  });
  return Object.assign(() => shown.close(), { holds: shown.holds });
}

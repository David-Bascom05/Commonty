// Links to photos and albums, as the viewer, an album and a shared album offer
// them (shared/links.js).
import { invoke, go, fail, when, size } from "../../app.js";
import { linkPopup, linksWith, offered } from "../../shared/links.js";

const ours = () => linksWith({ invoke, fail, size, when, go });
let on = false;
// whether a link made now would open, as last heard
export const linked = () => on;
// the same; `then` is told when it is another answer, and which
export function linkable(then) {
  ours();
  offered().then((now) => { if (now.on !== on) { on = now.on; then?.(on); } });
  return on;
}
export const copyLink = (from) => { ours(); return linkPopup("photos", from); };

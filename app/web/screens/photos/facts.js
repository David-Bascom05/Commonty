// What a photo's details say under it (docs/design/photos.md, Details), in
// the words cameras use. Nothing for what is not known.
"use strict";

const short = (n) => String(Number(n.toFixed(1)));

// "1/125 s, f/6.3, ISO 400"
export function exposure(s) {
  const time = s.exposure && (s.exposure < 0.4 ? `1/${Math.round(1 / s.exposure)} s` : `${short(s.exposure)} s`);
  return [time, s.aperture && `f/${short(s.aperture)}`, s.iso && `ISO ${s.iso}`].filter(Boolean).join(", ");
}
// "NIKKOR Z 24-70mm, 35 mm (52 mm on 35 mm film)"
export function lens(s) {
  const film = s.focal35 && (!s.focal || Math.abs(s.focal35 - s.focal) >= 1);
  const long = [s.focal && `${short(s.focal)} mm`, film && (s.focal ? `(${s.focal35} mm on 35 mm film)` : `${s.focal35} mm on 35 mm film`)].filter(Boolean).join(" ");
  return [s.lens, long].filter(Boolean).join(", ");
}
// "6048 x 4024, 24 megapixels, 27.4 MB"
export function measure(d, bytes) {
  const all = d.width * d.height;
  const mega = all / 1e6;
  return [all && `${d.width} x ${d.height}`, all && d.media !== 1 && mega >= 0.95 && `${mega < 10 ? short(mega) : Math.round(mega)} megapixels`, d.bytes && bytes(d.bytes)].filter(Boolean).join(", ");
}
export function place(d) {
  if (!d.place) return "";
  const at = `${d.place.lat.toFixed(4)}, ${d.place.lon.toFixed(4)}`;
  return d.near ? `Near ${d.near} (${at})` : at;
}
// which picture of a camera's raw file is shown: the one its camera put in
// it, or the sensor's own, once it has been edited (photos-types.md)
export const raw = (s) => ({ camera: "Camera\u2019s picture", developed: "Developed", unread: "Camera\u2019s picture, this RAW can\u2019t be edited yet" })[s.raw] ?? "";

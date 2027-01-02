// What a photo's details say under it (docs/design/photos.md, Details), in
// the words cameras use. Nothing for what is not known.
"use strict";

const short = (n) => String(Number(n.toFixed(1)));

// "35 mm, f/6.3, 1/125, ISO 400"
export function exposure(s) {
  const time = s.exposure && (s.exposure < 0.4 ? `1/${Math.round(1 / s.exposure)}` : `${short(s.exposure)} s`);
  return [s.focal && `${short(s.focal)} mm`, s.aperture && `f/${short(s.aperture)}`, time, s.iso && `ISO ${s.iso}`].filter(Boolean).join(", ");
}
// "NIKKOR Z 24-70mm, as 52 mm on 35 mm film"
export function lens(s) {
  const film = s.focal35 && (!s.focal || Math.abs(s.focal35 - s.focal) >= 1);
  return [s.lens, film && `as ${s.focal35} mm on 35 mm film`].filter(Boolean).join(", ");
}
// "6048 x 4024, 24 megapixels, 27.4 MB"
export function measure(d, bytes) {
  const all = d.width * d.height;
  const mega = all / 1e6;
  return [all && `${d.width} x ${d.height}`, all && d.media !== 1 && mega >= 0.95 && `${mega < 10 ? short(mega) : Math.round(mega)} megapixels`, d.bytes && bytes(d.bytes)].filter(Boolean).join(", ");
}
// by its name; in numbers only where no town is near
export const place = (d) => (!d.place ? "" : d.near ?? `${d.place.lat.toFixed(4)}, ${d.place.lon.toFixed(4)}`);

// What stands behind a web link, shown in the page itself (docs/design/pages.md, Live
// content): only once the person asks for it on that very card, and until the page is
// left. The frame is shared/embed-frame.js's
"use strict";

// the address as it may be shown, or null: a website's by its name, over https (the app
// looks again, app/tauri/src/live.rs)
export function mayShow(address) {
  let u;
  try { u = new URL(address); } catch { return null; }
  if (u.protocol !== "https:" || u.username || u.password || u.port) return null;
  if (!/^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z][a-z0-9-]*[a-z0-9]$/.test(u.hostname) || /\.(localhost|local|internal|lan|home|corp|intranet|arpa|onion)$/.test(u.hostname)) return null;
  return u.href;
}

// not on Android, where the app refuses it too (HERE in app/tauri/src/live.rs)
export const showsHere = (agent = navigator.userAgent) => !/android/i.test(agent);

const YT = /^[\w-]{6,20}$/;
// a site's own address for being shown in another page, where it has one. No key and no
// account of ours is in any of them
export function showing(address) {
  const url = mayShow(address);
  if (!url) return null;
  const u = new URL(url), host = u.hostname.replace(/^(www|m)\./, ""), path = u.pathname.split("/").filter(Boolean), at = (s) => mayShow(s);
  const film = host === "youtu.be" ? path[0] : host === "youtube.com" ? (path[0] === "watch" ? u.searchParams.get("v") : /^(shorts|live|embed)$/.test(path[0]) ? path[1] : null) : null;
  if (film && YT.test(film)) {
    const from = /^(\d+)s?$/.exec(u.searchParams.get("t") ?? u.searchParams.get("start") ?? "")?.[1];
    return at(`https://www.youtube-nocookie.com/embed/${film}${from ? `?start=${from}` : ""}`);
  }
  if (host === "vimeo.com" && /^\d+$/.test(path[0] ?? "")) return at(`https://player.vimeo.com/video/${path[0]}${/^[0-9a-f]+$/.test(path[1] ?? "") ? `?h=${path[1]}` : ""}`);
  if (host === "loom.com" && path[0] === "share" && path[1]) return at(`https://www.loom.com/embed/${path[1]}`);
  if (host === "open.spotify.com" && path.length >= 2 && !/^embed$/.test(path[0])) return at(`https://open.spotify.com/embed/${path.slice(-2).join("/")}`);
  if (host === "codepen.io" && path[1] === "pen" && path[2]) return at(`https://codepen.io/${path[0]}/embed/${path[2]}?default-tab=result`);
  if (host === "figma.com" && ["file", "design", "proto", "board"].includes(path[0])) return at(`https://www.figma.com/embed?embed_host=share&url=${encodeURIComponent(url)}`);
  if (host === "openstreetmap.org" && /^#map=/.test(u.hash)) {
    const [zoom, lat, lon] = u.hash.slice(5).split("&")[0].split("/").map(Number);
    if ([zoom, lat, lon].every(Number.isFinite)) {
      const w = 360 / 2 ** zoom, box = [lon - w, lat - w / 2, lon + w, lat + w / 2].map((n) => n.toFixed(5));
      return at(`https://www.openstreetmap.org/export/embed.html?bbox=${box.join("%2C")}`);
    }
  }
  if (/^google\.[a-z.]+$/.test(host) && path[0] === "maps" && !/^embed$/.test(path[1])) {
    const place = /@(-?[\d.]+),(-?[\d.]+),([\d.]+)z/.exec(u.pathname), name = path[1] === "place" ? path[2] : null;
    const q = name ? decodeURIComponent(name).replaceAll("+", " ") : u.searchParams.get("q") ?? (place ? `${place[1]},${place[2]}` : null);
    if (q) return at(`https://www.google.com/maps?q=${encodeURIComponent(q)}${place ? `&z=${Math.round(Number(place[3]))}` : ""}&output=embed`);
  }
  return url;
}
// a film or a map is wide, anything else tall
export const shapeOf = (address) => (/youtube|vimeo|loom/.test(new URL(address).hostname) ? "film" : /spotify/.test(new URL(address).hostname) ? "sound" : "site");

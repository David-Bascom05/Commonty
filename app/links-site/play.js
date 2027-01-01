// The service worker that lets a film or a song play from its middle: the
// browser's own player asks for parts of /_/play/<token>, and the page, which
// has the key, opens them. It answers a player only, with a film's or a
// sound's type: nothing shared can be opened as a page through it. Every other
// request goes its way untouched. It keeps nothing.
"use strict";

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (url.origin === self.location.origin && url.pathname.startsWith("/_/play/")) e.respondWith(part(e, url.pathname.slice(8)));
});

const nothing = (status) => new Response(null, { status, headers: { "cache-control": "no-store" } });

async function part({ request, clientId }, token) {
  if (request.method !== "GET" || request.mode === "navigate" || !["video", "audio"].includes(request.destination)) return nothing(404);
  const page = await self.clients.get(clientId);
  const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.get("range") ?? "bytes=0-");
  if (!page || !range) return nothing(404);
  const got = await new Promise((done) => {
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = (m) => done(m.data);
    page.postMessage({ token, from: Number(range[1]), to: range[2] ? Number(range[2]) + 1 : null }, [port2]);
  });
  if (!got || !/^(video|audio)\/[a-z0-9-]+$/.test(got.type)) return nothing(404);
  if (!got.bytes) return nothing(416);
  const { from, size, type, bytes } = got;
  return new Response(bytes, { status: 206, headers: {
    "content-type": type, "content-length": String(bytes.byteLength), "content-range": `bytes ${from}-${from + bytes.byteLength - 1}/${size}`,
    "accept-ranges": "bytes", "cache-control": "no-store", "x-content-type-options": "nosniff", "content-security-policy": "sandbox; default-src 'none'",
  } });
}

// What a collage's page asks of the device. One made together in a shared
// album names the album beside each request (app/photos/src/
// photos_collage_together.rs): its photos are then that album's.
"use strict";

let now = null;
const invoke = (action) => window.__TAURI__.core.invoke("photos", { action });

// for one collage, whatever page is open when it is asked
export const asks = (album) => (action) => invoke(album ? { ...action, together: album } : action);
// the album of the collage that is open, or none
export const within = (album) => { now = album ?? null; };
export const ask = (action) => asks(now)(action);

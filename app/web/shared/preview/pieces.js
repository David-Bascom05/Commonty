// A file in the pieces an app hands it over in, for a viewer's `bytes`:
// `get(from)` answers { size, id, data }, `id` which bytes these are
"use strict";

export async function pieces(get) {
  const out = [];
  for (let had = 0, size = 1, id = null; had < size;) {
    const b = await get(had);
    if (had && b.id !== id) throw new Error("the file changed while it was read");
    ({ size, id } = b);
    if (!b.data) break;
    out.push(b.data);
    had += (b.data.length / 4) * 3 - (b.data.endsWith("==") ? 2 : b.data.endsWith("=") ? 1 : 0);
  }
  return out;
}

// The grid's pictures, read and decoded off the page's thread (photos.js,
// tilePicture): each tile's picture fetched from the `photo:` scheme,
// decoded, cut square from its middle and fitted to the tile's size in
// device pixels, then handed to the page, which only draws it. One job a
// message; the page keeps how many run at once and which go first.
"use strict";

self.onmessage = async ({ data: { job, url, px } }) => {
  let answer;
  try {
    answer = await fetch(url);
  } catch {
    // a read this worker may not make (an engine whose workers cannot reach
    // the scheme): the page decodes them itself from now on
    self.postMessage({ job, cannot: true });
    return;
  }
  try {
    if (!answer.ok) throw new Error(String(answer.status));
    const whole = await createImageBitmap(await answer.blob());
    const side = Math.min(whole.width, whole.height);
    const bitmap = await createImageBitmap(whole, Math.floor((whole.width - side) / 2), Math.floor((whole.height - side) / 2), side, side,
      { resizeWidth: px, resizeHeight: px, resizeQuality: "high" });
    whole.close();
    self.postMessage({ job, bitmap }, [bitmap]);
  } catch {
    // no picture for this one (none made, or one this engine cannot read)
    self.postMessage({ job, bitmap: null });
  }
};

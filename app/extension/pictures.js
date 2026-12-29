// The square pictures in sight on this page, as dark and light dots, for the
// app to look for a QR code in them (docs/design/extension.md): put here by a
// press in the popup alone. One from another address is not the page's to read
(async () => {
  const MOST = 1024, seen = [];
  const roots = [document];
  for (const root of roots) for (const e of root.querySelectorAll("*")) {
    const inner = e.shadowRoot ?? (e instanceof HTMLElement ? e.openOrClosedShadowRoot ?? chrome.dom?.openOrClosedShadowRoot?.(e) : null);
    if (inner) roots.push(inner);
    if (!/^(img|canvas|svg)$/i.test(e.localName)) continue;
    const { width: w, height: h } = e.getBoundingClientRect();
    if (w < 40 || h < 40 || w / h > 1.4 || h / w > 1.4 || !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    seen.push({ e, w, h });
  }
  // a drawing in the page's own words, as a picture: nothing in it runs or is fetched
  const drawn = async (svg, w, h) => {
    const copy = svg.cloneNode(true);
    copy.setAttribute("width", w); copy.setAttribute("height", h);
    copy.style.color = getComputedStyle(svg).color;
    const text = new XMLSerializer().serializeToString(copy);
    if (text.length > 2_000_000) return null;
    const i = new Image();
    i.src = `data:image/svg+xml,${encodeURIComponent(text)}`;
    await i.decode();
    return i;
  };
  const dots = async ({ e, w, h }) => {
    const kind = e.localName.toLowerCase(), up = Math.min(3, MOST / Math.max(w, h));
    // as large as it is, or three times as large as it is shown for a drawing
    let [wide, high] = kind === "img" ? [e.naturalWidth, e.naturalHeight] : kind === "canvas" ? [e.width, e.height] : [w * up, h * up];
    if (!wide || !high) [wide, high] = [w * up, h * up];
    const down = Math.min(1, MOST / Math.max(wide, high));
    [wide, high] = [Math.round(wide * down), Math.round(high * down)];
    if (wide < 21 || high < 21) return null;
    const from = kind === "svg" ? await drawn(e, wide, high) : e;
    if (!from) return null;
    const c = new OffscreenCanvas(wide, high).getContext("2d", { willReadFrequently: true });
    c.drawImage(from, 0, 0, wide, high);
    const { data } = c.getImageData(0, 0, wide, high);
    // where nothing is drawn: the other end from what is, as light on a dark page
    let [sum, solid] = [0, 0];
    for (let i = 0; i < data.length; i += 4) if (data[i + 3] > 127) { sum += data[i] * .3 + data[i + 1] * .59 + data[i + 2] * .11; solid++; }
    if (!solid) return null;
    const under = solid < wide * high && sum / solid > 127 ? 0 : 255;
    const light = new Uint8Array(wide * high);
    let [low, top] = [255, 0];
    for (let i = 0; i < light.length; i++) {
      const [r, g, b, a] = [data[4 * i], data[4 * i + 1], data[4 * i + 2], data[4 * i + 3] / 255];
      light[i] = (r * .3 + g * .59 + b * .11) * a + under * (1 - a);
      low = Math.min(low, light[i]); top = Math.max(top, light[i]);
    }
    if (top - low < 40) return null;
    const row = Math.ceil(wide / 8), bits = new Uint8Array(row * high);
    for (let y = 0; y < high; y++) for (let x = 0; x < wide; x++) if (light[y * wide + x] < (low + top) / 2) bits[y * row + (x >> 3)] |= 128 >> (x & 7);
    let text = "";
    for (let i = 0; i < bits.length; i += 8192) text += String.fromCharCode(...bits.subarray(i, i + 8192));
    return { wide, high, dots: btoa(text) };
  };
  const out = [];
  // the largest first: a page has few, and only so many are looked at
  for (const p of seen.sort((a, b) => b.w * b.h - a.w * a.h).slice(0, 6)) out.push(await dots(p).catch(() => null));
  return out.filter(Boolean);
})();

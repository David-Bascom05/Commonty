// A part's own styles, taken in once with the first screen that loads the
// part and shared by every one of it on the page: never a <style> an element
"use strict";

const had = new Set();

// a sheet's top-level rules, each on its own
export function rules(css) {
  const out = [];
  let depth = 0, from = 0;
  for (let i = 0; i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) { out.push(css.slice(from, i + 1).trim()); from = i + 1; }
  }
  return out;
}

export function adopt(name, css) {
  if (had.has(name)) return;
  had.add(name);
  try {
    const s = new CSSStyleSheet();
    s.replaceSync(css);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, s];
  } catch {
    // WebKit before 16.4 (older Macs) adopts none: the rules join the kit's
    // own sheet, which the content policy allows and a <style> it does not
    const s = document.styleSheets[0];
    for (const r of rules(css)) try { s.insertRule(r, s.cssRules.length); } catch { /* a selector it does not know */ }
  }
}

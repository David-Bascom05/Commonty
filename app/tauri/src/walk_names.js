// What each of the walk's screens shows (walk.rs, WALK_NAMES), for the guides'
// test (tests/web/guide-walk.mjs): after a step, the screen, where in it one
// is, what was pressed on the way there, and every name in sight.
{
  const words = (s) => (s ?? "").replace(/\s+/g, " ").trim();
  const seen = (e) => e.checkVisibility({ opacityProperty: true, visibilityProperty: true }) && e.getClientRects().length > 0;
  // what a control or a text is called: as written, as read out, and its hint
  const names = (e) => {
    const own = [e.getAttribute("aria-label"), e.getAttribute("title"), e.getAttribute("placeholder"), e.dataset.placeholder, e.dataset.hint];
    if (e.matches("button, a, label, summary, h1, h2, h3, h4, [role]") && e.textContent.length < 200) own.push(e.textContent);
    if (e.localName === "input" && ["button", "submit"].includes(e.type)) own.push(e.value);
    for (const n of e.childNodes) if (n.nodeType === 3) own.push(n.data);
    return own.map(words).filter((w) => w && w.length < 160);
  };
  const all = (sel) => [...new Set([...document.querySelectorAll(sel)].filter(seen).flatMap(names))];
  let pressed = [];
  document.addEventListener("click", (e) => {
    const b = e.target.closest?.("button, a, label, summary, [role]");
    if (b) pressed.push(names(b));
  }, true);
  const looks = window.__guideLooks = [];
  window.__guideLook = async (step) => {
    const look = { step, wide: innerWidth > 720 };
    looks.push(look);
    look.pressed = pressed;
    pressed = [];
    look.app = words(document.querySelector("c-header:not([hidden]) .name")?.textContent);
    look.at = all("h1, h2, [aria-current]:not([aria-current=false]), [aria-selected=true], [aria-expanded=true], [aria-pressed=true]");
    // a closed list's choices are names too
    look.names = [...new Set([...all("body *:not(script, style)"), ...[...document.querySelectorAll("select")].filter(seen).flatMap((s) => [...s.options].map((o) => words(o.textContent)))])];
    look.screen = (await window.__w.import("./app.js")).here();
  };
}

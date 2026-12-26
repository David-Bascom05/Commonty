// Whether what a person presses has really been before their eyes
// (docs/design/extension.md, Clickjacking)
const LONG_ENOUGH = 250;

/** Watches `at`; the answer says whether all of it has been drawn on the
 *  screen for a moment, not covered, faded or filtered by the page: the
 *  browser's own word */
export function watch(at) {
  // Firefox has no such word: the page there is asked at each press (box.js)
  const says = "isVisible" in IntersectionObserverEntry.prototype;
  let since = 0;
  new IntersectionObserver((all) => {
    const e = all.at(-1);
    const seen = e.isIntersecting && e.intersectionRatio > 0.99 && (e.isVisible || !says);
    since = seen ? since || performance.now() : 0;
    document.body.dataset.seen = String(seen);
  }, { threshold: [0, 0.5, 0.995, 1], trackVisibility: true, delay: 100 }).observe(at);
  return () => since > 0 && performance.now() - since > LONG_ENOUGH;
}

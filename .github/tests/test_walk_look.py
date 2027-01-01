"""When the walk looks at a step (app/tauri/src/walk_look.js): not before what
the act began has ended, and not held up by a clock that ran before it."""
import json
import pathlib
import subprocess
import unittest

LOOK = pathlib.Path(__file__).resolve().parents[2] / "app/tauri/src/walk_look.js"
LAYOUT = LOOK.with_name("walk_layout.js")

# a page with time of its own: `run(ms)` lets it pass, `step(act)` is a step
# whose act shows its result at once, and gives how long it was looked at
PAGE = """
let now = 0, last = 0; const line = new Map();
const later = (f, ms = 0) => { line.set(++last, { at: now + Math.max(0, Number(ms) || 0), f }); return last; };
const turn = () => new Promise((r) => setImmediate(r));
globalThis.window = globalThis; globalThis.document = { getAnimations: () => [] };
const real = { set: setTimeout, clear: clearTimeout };
globalThis.setTimeout = later; globalThis.clearTimeout = (id) => line.delete(id);
globalThis.requestAnimationFrame = (f) => later(f, 16);
Date.now = () => now;
globalThis.__TAURI__ = { core: { invoke: async () => null } }; globalThis.__errors = []; globalThis.__steps = [];
%s
const run = async (until) => { while (!until()) { await turn(); const [id, t] = [...line].sort((a, b) => a[1].at - b[1].at || a[0] - b[0])[0]; line.delete(id); now = Math.max(now, t.at); t.f(); await turn(); } };
const pass = (ms) => { const end = now + ms; later(() => {}, ms); return run(() => now >= end); };
const step = async (act = () => {}, still = false) => { let shown = false; const check = () => shown || still; window.__before(check); act(); shown = true; const from = now; let done = false; window.__look("Step", check, still, 30000).then(() => { done = true; }); await run(() => done); return now - from; };
const clock = async (ms) => { for (;;) await new Promise((ok) => setTimeout(ok, ms)); };
function readyMap() {}
"""


def looked(script):
    said = subprocess.run(["node", "--input-type=module", "-e", PAGE % LOOK.read_text() + f"const out = await (async () => {{ {script} }})(); console.log(JSON.stringify(out)); process.exit(0);"],
                          capture_output=True, text=True, timeout=60)
    assert said.returncode == 0, said.stderr
    return json.loads(said.stdout)


class Look(unittest.TestCase):
    def test_a_page_at_rest_is_looked_at_at_once(self):
        self.assertLess(looked("return step();"), 100)

    def test_what_the_act_began_is_waited_for(self):
        self.assertGreaterEqual(looked("return step(() => setTimeout(() => {}, 600));"), 600)
        # one timer after another too, whatever their length
        self.assertGreaterEqual(looked("return step(() => setTimeout(() => setTimeout(() => {}, 300), 500));"), 800)

    def test_a_clock_that_ran_before_the_act_holds_nothing_up(self):
        self.assertLess(looked("clock(500); await pass(1200); return step();"), 100)

    def test_a_clock_the_act_started_does_until_the_longest_wait(self):
        self.assertGreaterEqual(looked("return step(() => { clock(500); });"), 1400)

    def test_a_timer_from_before_that_has_not_repeated_is_waited_for(self):
        self.assertGreaterEqual(looked("setTimeout(() => {}, 900); return step();"), 900)

    def test_the_act_s_own_timer_is_waited_for_beside_a_clock_as_long(self):
        self.assertGreaterEqual(looked("clock(500); await pass(1200); return step(() => setTimeout(() => {}, 500));"), 500)

    def test_the_map_got_ready_is_waited_for_the_first_time_alone(self):
        first, then = looked("const act = () => setTimeout(readyMap, 1000); return [await step(act), await step(act)];")
        self.assertGreaterEqual(first, 1000)
        self.assertLess(then, 100)

    def test_what_must_not_happen_has_its_whole_time(self):
        self.assertGreaterEqual(looked("clock(500); await pass(1200); return step(() => {}, true);"), 1400)

    # the layout check after the window took another size, on a page whose grid
    # draws anew once its own observer hears of it. `draws`: how long the page
    # takes for each drawing; `more`: what the grid does then
    # `ask`: what is asked, which may be the walk's own way back to a size
    def laid(self, draws, more="", resized="true", ask=None):
        return looked("""
          const watched = [];
          globalThis.ResizeObserver = class { constructor(f) { this.f = f; } observe() { this.was = -1; watched.push(this); } disconnect() { watched.splice(watched.indexOf(this), 1); } };
          document.documentElement = { clientWidth: 1440 }; document.createRange = () => ({});
          // a drawing: the frames asked for before it, then the observers, oldest first
          const frames = [];
          window.__unwrapped.frame = () => new Promise((done) => frames.push(done));
          const draw = () => { frames.splice(0).forEach((f) => f()); if (%s) for (const o of [...watched]) if (o.was !== document.documentElement.clientWidth) { o.was = document.documentElement.clientWidth; o.f(); } later(draw, %d); };
          const page = { grid: 0 };
          new ResizeObserver(() => { page.grid = document.documentElement.clientWidth; %s }).observe();
          draw(); await pass(1000); watched[0].was = 1440;
          (0, eval)(%s);
          document.documentElement.clientWidth = 1024; const from = now; let said = null;
          %s.then((drawn) => { said = { drawn, ms: now - from, grid: page.grid, more: page.more }; });
          await run(() => said); return said;
        """ % ("true" if draws else "now < 1000", draws or 16, more, json.dumps(LAYOUT.read_text()), ask or f"window.__laidOut({resized})"))

    def test_a_new_size_is_looked_at_once_the_page_has_drawn_it(self):
        quick, slow = self.laid(16), self.laid(400)
        self.assertEqual((quick["grid"], slow["grid"]), (1024, 1024), "a slow machine's too")
        self.assertTrue(quick["drawn"] and slow["drawn"])
        self.assertLess(quick["ms"], 100)

    def test_the_next_step_begins_once_the_page_is_back_at_its_size(self):
        back = """(window.innerWidth = 1024, window.__layoutAt("PhotoCrop", "1024x800", 1024, false, false))"""
        self.assertEqual(self.laid(400, ask=back)["grid"], 1024, "a slow machine's too")

    def test_what_a_new_size_began_is_waited_for_and_a_clock_is_not(self):
        self.assertTrue(self.laid(16, "setTimeout(() => { page.more = true; }, 100);")["more"])
        self.assertLess(self.laid(16, "(function tick() { setTimeout(tick, 50); })();")["ms"], 300)

    def test_a_page_that_draws_no_more_is_said(self):
        self.assertFalse(self.laid(0)["drawn"])

    def test_without_a_new_size_it_has_its_whole_time(self):
        self.assertGreaterEqual(self.laid(16, resized="false")["ms"], 150)


if __name__ == "__main__":
    unittest.main()

// A browser made to crash at a known place: the error names the signal and
// the functions it was in, from Chromium and from a library (crash.mjs).
//   node crash-test.mjs <chromium>
import { browser } from "./corner.mjs";

const b = await browser(process.argv[2]);
await b.send("Target.getTargets");
const from = Date.now(), said = await b.send("Browser.crash").then(() => "nothing", (e) => e.message);
const missing = ["Chromium ended (SIGTRAP)", "DomainDispatcherImpl5crash", "BrowserMainLoop18RunMainMessageLoop", "g_main_context_iteration"].filter((w) => !said.includes(w));
if (missing.length) { console.error(`not said: ${missing.join(", ")}\n${said}`); process.exitCode = 1; } else console.log(`crash: its stack is said, ${Date.now() - from} ms after it`);

import { open, pages, errors, b, core, srv, stub, is, result } from "./top.mjs";
const S = (process.env.OUT ?? "/tmp/"); const p = await open({ width: 1440, height: 900 }), w = (n) => p.waitForTimeout(n); stub.files = async () => ({ files: [] });
const id = (await pages({ do: "add_page", section: "private" })).id; const bl = (await pages({ do: "read", page: id })).blocks[0].id;
await pages({ do: "edit", page: id, edits: [{ do: "set_text", block: bl, text: "Plan" }, { do: "set_type", block: bl, type: "h1" }, { do: "add_block", after: bl, new: "t", type: "todo" }, { do: "set_text", block: "t", text: "pack" }] });
await p.evaluate((q) => import("/app.js").then((a) => a.go("pages", q)), { page: id }); await w(400);
await p.locator(".pmenu-open").click(); await p.locator(".pmenu-item", { hasText: "History" }).click(); await w(600);
is("the page now is shown at once", [await p.locator(".hitem").first().getAttribute("aria-pressed"), await p.locator(".hblock .words").allTextContents()], ["true", ["Plan", "pack"]]);
for (const [x, y] of [[1440, 900], [390, 844]]) { await p.setViewportSize({ width: x, height: y }); await w(150); is(`fits ${x}`, await p.evaluate(() => { const c = document.querySelector(".c-popup"), y = c.querySelector(".c-popup-body"), r = c.getBoundingClientRect(); return y.scrollWidth <= y.clientWidth && r.right <= innerWidth && r.bottom <= innerHeight; }), true); }
is("errors", errors, []); console.log("history", result()); await b.close(); core.kill(); srv.close();

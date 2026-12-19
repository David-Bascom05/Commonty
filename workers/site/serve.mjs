// commonty.org on this machine, as Cloudflare serves it: the built files
// with _headers and _redirects, /x to /x/, the 404 page, and the Worker for
// what no file matches (/release.json answers the built-in release)
//   node serve.mjs <built folder> [port]
import { createServer } from "node:http";
import { existsSync, readFileSync, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { SECURITY } from "./headers.mjs";

const [dir, port = "8788"] = process.argv.slice(2);
const TYPES = { ".html": "text/html; charset=utf-8", ".css": "text/css", ".js": "text/javascript", ".json": "application/json",
  ".svg": "image/svg+xml", ".woff2": "font/woff2", ".txt": "text/plain; charset=utf-8" };
const redirects = readFileSync(join(dir, "_redirects"), "utf8").trim().split("\n").map((l) => l.split(/\s+/));

createServer((req, res) => {
  const url = new URL(req.url, "http://localhost");
  const send = (status, body, type, extra = {}) => {
    res.writeHead(status, { ...SECURITY, "content-type": type, ...extra });
    res.end(body);
  };
  const r = redirects.find(([from]) => from === url.pathname);
  if (r) return send(Number(r[2]), "", "text/plain", { location: r[1] });
  if (url.pathname === "/release.json") return send(200, readFileSync(join(dir, "release.baked.json")), TYPES[".json"]);
  const path = normalize(decodeURIComponent(url.pathname)).replace(/^(\.\.[/\\])+/, "");
  let file = join(dir, path);
  if (existsSync(file) && statSync(file).isDirectory()) {
    if (!url.pathname.endsWith("/")) return send(307, "", "text/plain", { location: `${url.pathname}/` });
    file = join(file, "index.html");
  }
  if (!existsSync(file) || path.includes("_headers") || path.includes("_redirects")) {
    return send(404, readFileSync(join(dir, "404.html")), TYPES[".html"]);
  }
  send(200, readFileSync(file), TYPES[extname(file)] ?? "application/octet-stream");
}).listen(Number(port), "127.0.0.1", () => console.log(`http://127.0.0.1:${port}/`));

// Makes a page in dist/ of each text in pages/: the first line is its title.
const { mkdirSync, readdirSync, readFileSync, writeFileSync } = require("node:fs");

const plain = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
mkdirSync("dist", { recursive: true });
for (const file of readdirSync("pages")) {
  const [title, ...rest] = readFileSync(`pages/${file}`, "utf8").trim().split("\n");
  const text = rest.filter(Boolean).map((p) => `<p>${plain(p)}</p>`).join("\n");
  writeFileSync(`dist/${file.replace(/\.txt$/, ".html")}`, `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>${plain(title)}</title>
<h1>${plain(title)}</h1>
${text}
</html>
`);
}

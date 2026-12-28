// Docs, as much of it as the app needs at start: the screen's own code, its
// style and the guides load the first time it is opened
import { el } from "../../kit/dom.js";

let screen = null;
let files = null;

const read = async (path) => {
  const r = await fetch(path);
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  return r.text();
};
// the order and every page, read once, at the same time as the screen's code
function guides() {
  files ??= Promise.all([read("guide/order.json"), read("guide/pages.txt")]);
  files.catch(() => { files = null; });
  return files;
}

export const docs = {
  frame: "app",
  service: "Docs",
  search: false,
  sub: true,
  render(params) {
    const box = el("div", { className: "docs-page" });
    Promise.all([import("./docs.js"), guides()]).then(([m, read]) => { screen = m; m.show(box, params, read); })
      .catch((e) => box.replaceChildren(el("p", { className: "empty", text: `The guides did not open: ${e.message ?? e}` })));
    return box;
  },
  back() { return screen?.back() ?? false; },
  // the header's search button on a phone
  onSearch() { screen?.find(); },
};

// the screens app.js opens by name
export const screens = {
  docs,
};

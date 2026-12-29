// The question to save a login just sent, over the page: an extension page in
// a frame. It never gets the password itself. A press counts as in the menu
import { el, note, STATES } from "./list.js";
import { watch } from "./seen.js";
const at = document.getElementById("list");
const port = chrome.runtime.connect({ name: `keep:${location.hash.slice(1)}` });
const seen = watch(at);
const press = (m) => (e) => { if (e.isTrusted && seen()) port.postMessage(m()); };
const size = () => port.postMessage({ do: "size", height: Math.ceil(document.body.getBoundingClientRect().height) });
const no = () => el("button", { className: "quiet", textContent: "Not now", onclick: press(() => ({ do: "no" })) });
const never = () => el("button", { className: "quiet never", textContent: "Not on this site", onclick: press(() => ({ do: "never" })) });

const field = (label, value) => {
  const input = el("input", { type: "text", value, spellcheck: false, autocomplete: "off" });
  return [el("label", {}, el("span", { textContent: label }), input), input];
};

function question(v) {
  const head = (words) => el("header", {}, el("img", { src: "icons/32.png", alt: "", width: 24, height: 24 }), el("h1", { textContent: words }));
  const [userRow, user] = field("User name", v.user);
  const [nameRow, name] = field("Name", v.host);
  const save = (words, m) => el("button", { className: "go", textContent: words, onclick: press(m) });
  if (v.ok.state === "new") {
    const folder = el("select", { ariaLabel: "Folder" }, el("option", { value: "", textContent: "None" }), ...(v.ok.folders ?? []).map((f) => el("option", { value: f.id, textContent: f.name })));
    const folderRow = v.ok.folders?.length ? el("label", {}, el("span", { textContent: "Folder" }), folder) : "";
    return [head("Save this login?"), nameRow, userRow, folderRow, el("footer", {}, never(), no(), save("Save", () => ({ do: "keep", name: name.value, user: user.value, folder: folder.value })))];
  }
  const pick = el("select", { ariaLabel: "Login" }, ...v.ok.logins.map((l) => el("option", { value: l.id, textContent: l.user ? `${l.name}, ${l.user}` : l.name })));
  const one = v.ok.logins[0];
  const which = v.ok.logins.length > 1 ? pick : el("p", { textContent: one.user ? `${one.name}, ${one.user}` : one.name });
  return [head("Save the new password?"), which, el("footer", {}, never(), no(), save("Update", () => ({ do: "keep", id: pick.value, user: v.user })))];
}

// a password pasted here that is kept for another site; the page has seen it
function warning(v) {
  const head = el("header", {}, el("img", { src: "icons/32.png", alt: "", width: 24, height: 24 }), el("h1", { textContent: "Is this the right site?" }));
  const close = el("button", { className: "quiet", textContent: "Close", onclick: press(() => ({ do: "no" })) });
  if (v.out !== undefined) return [head, el("p", { textContent: v.out ? "Taken out. This page may have read it: if you do not trust the page, change that password." : "It could not be taken out: clear the field yourself." }), el("footer", {}, close)];
  return [head, el("p", { textContent: `This password is saved for ${v.of.site} (${v.of.name}).` }), el("p", { textContent: `This page is ${v.host}.` }),
    el("footer", {}, el("button", { className: "quiet", textContent: "Leave it", onclick: press(() => ({ do: "no" })) }), el("button", { className: "go", textContent: "Take it out", onclick: press(() => ({ do: "out" })) }))];
}

port.onMessage.addListener((v) => {
  if (v.of || v.out !== undefined) at.replaceChildren(...warning(v));
  else if (v.done) at.replaceChildren(note("Saved in Commonty"));
  else if (v.ok?.state === "same") at.replaceChildren(note(v.user ? "There is a login for this user name already. Look at it in Commonty" : "Already saved in Commonty"));
  else if (v.ok) at.replaceChildren(...question(v));
  else {
    const [words, button, m] = STATES[v.why] ?? [v.error ?? "Something went wrong"];
    const go = button && el("button", { className: "go", textContent: button });
    if (go) go.onclick = (e) => {
      press(() => m)(e);
      // Passwords is opened in the app: then on from here
      if (v.why === "closed") { go.textContent = "Continue"; go.onclick = press(() => ({ do: "again" })); }
    };
    at.replaceChildren(el("header", {}, el("img", { src: "icons/32.png", alt: "", width: 24, height: 24 }), el("h1", { textContent: button ? "Save this login?" : "Not saved" })), el("p", { textContent: words }), el("footer", {}, never(), no(), go));
  }
  size();
});

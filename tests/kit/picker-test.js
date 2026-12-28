// The kit's picker (app/web/kit/picker.js) on a page of its own: beside what
// was pressed and never over it, by keyboard, a thousand entries, one and
// several, new ones, late ones. Counts and places, no clock
import { el } from "/kit/dom.js";
import { picker } from "/kit/picker.js";
import { menu } from "/kit/menu.js";
import "/kit/property.js";
import "/kit/select.js";

const bad = [], said = {};
const check = (what, ok) => { if (!ok) bad.push(what); };
const frame = () => new Promise((d) => requestAnimationFrame(() => setTimeout(d, 0)));
const sleep = (ms) => new Promise((d) => setTimeout(d, ms));
const phone = innerWidth <= 600;
const panel = () => document.querySelector(".c-picker");
const field = () => panel().querySelector("input");
const words = () => [...panel().querySelectorAll("[role=option] .pick-words")].map((e) => e.textContent);
const at = () => panel().querySelector(".pick-line.at .pick-words")?.textContent;
const key = (k, to = document.activeElement) => { const e = new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }); to.dispatchEvent(e); return e; };
const type = async (t) => { field().value = t; field().dispatchEvent(new Event("input", { bubbles: true })); await frame(); };
const press = (e) => { e.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })); e.focus(); e.click(); };
const button = (left, top, onclick) => { const b = el("button", { type: "button", text: "Press", style: `position:fixed;left:${left}px;top:${top}px;width:60px;height:26px`, onclick }); document.getElementById("view").append(b); return b; };

const many = Array.from({ length: 1000 }, (_, i) => ({ value: i, label: `Person ${i}`, hint: `P-${i}`, group: i < 500 ? "Here" : "Elsewhere" }));
const few = [{ value: "a", label: "Élan" }, { value: "b", label: "Bug", disabled: true }, { value: "c", label: "Chore" }];

async function places() {
  let seen = 0;
  for (const items of [many, few]) for (const x of [0, 430, innerWidth - 60]) for (const y of [0, 150, 280, 420, innerHeight - 26, innerHeight + 300]) {
    const b = button(x, y, () => picker(b, { label: "Who", items, onpick() {} }));
    press(b);
    await frame();
    const p = panel().getBoundingClientRect(), a = b.getBoundingClientRect(), where = `${items.length} at ${x}, ${y}`;
    check(`${where}: outside the window`, p.left >= 0 && p.top >= 0 && p.right <= innerWidth && p.bottom <= innerHeight);
    if (phone) check(`${where}: not at the bottom of a phone`, p.bottom === innerHeight && p.width === innerWidth && p.height <= innerHeight * .7 + 1);
    else {
      check(`${where}: over what was pressed`, p.top >= a.bottom || p.bottom <= a.top);
      await type("Person 7");
      const q = panel().getBoundingClientRect();
      check(`${where}: moved while typed into`, q.top === p.top && q.height === p.height);
    }
    press(b);
    check(`${where}: open after a second press`, !panel());
    b.remove();
    seen++;
  }
  said["places tried"] = seen;
}

async function keys() {
  let got = [], pageHeard = 0;
  const hears = () => pageHeard++;
  document.addEventListener("keydown", hears);
  const b = button(20, 60, () => picker(b, { label: "Who", items: many, value: 700, onpick: (...a) => got.push(a) }));
  press(b);
  await frame();
  check("the field has the focus", document.activeElement === field());
  check("opens at what is picked now", at() === "Person 700" && panel().querySelector(".at").ariaSelected === "true");
  said["rows in the page of 1,000"] = panel().querySelectorAll(".pick-line").length;
  check("more rows than the view needs", panel().querySelectorAll(".pick-line").length < 40);
  key("ArrowDown"); key("ArrowDown"); key("ArrowUp");
  check("the arrows", at() === "Person 701");
  check("a screen reader is told which", field().ariaActiveDescendantElement?.textContent.includes("Person 701"));
  key("PageDown");
  const line = panel().querySelector(".pick-line.at").getBoundingClientRect(), box = panel().querySelector(".pick-list").getBoundingClientRect();
  check("the one it is at is in view", line.top >= box.top - 1 && line.bottom <= box.bottom + 1);
  await type("p-99");
  check("found by the hint too", words().join() === ["99", ...Array.from({ length: 10 }, (_, i) => `99${i}`)].map((n) => `Person ${n}`).join());
  key("ArrowUp");
  check("up from the first is the last", at() === "Person 999");
  key("ArrowDown");
  check("Enter is taken", key("Enter").defaultPrevented);
  check("Enter picks and closes", !panel() && got.join() === "99");
  check("the focus is given back", document.activeElement === b);
  press(b); await frame();
  await type("nobody");
  check("nothing found is said", panel().textContent.includes("Nothing found"));
  key("Enter");
  check("Enter on nothing", panel() && got.length === 1);
  check("the page heard its keys", pageHeard === 0);
  key("Escape");
  check("Esc closes", !panel() && document.activeElement === b);
  press(b); await frame(); key("Tab");
  check("Tab closes", !panel());
  document.removeEventListener("keydown", hears);
  b.remove();
}

async function several() {
  const got = [];
  let b;
  const open = () => picker(b, { label: "Labels", items: few, many: true, value: ["c"], find: () => b, onnew: (t) => got.push(["new", t]),
    // the page is drawn anew at every pick
    onpick: (v, on) => { got.push([v, on]); b.remove(); b = button(20, 60, open); } });
  b = button(20, 60, open);
  press(b); await frame();
  await type("elan");
  key("Enter");
  key("Enter");
  await type("");
  panel().querySelectorAll("[role=option]")[2].click();
  panel().querySelectorAll("[role=option]")[1].click();
  check("several on and off, none of them the one that is off", JSON.stringify(got) === '[["a",true],["a",false],["c",false]]');
  window.dispatchEvent(new Event("resize"));
  await frame(); await frame();
  check("closed when the page was drawn anew", Boolean(panel()));
  press(b);
  check("a second press on what was drawn anew", !panel());
  // what only some of them have is dashed, and picked for all with one press
  press(button(20, 120, () => picker(document.activeElement, { label: "Labels", many: true, value: ["a"], some: ["b"], items: [{ value: "a", label: "A" }, { value: "b", label: "B" }], onpick: (v, on) => got.push(["part", v, on]) }))); await frame();
  const part = [...panel().querySelectorAll("[role=option]")];
  check("some of them is not told from all", part[1].ariaChecked === "mixed" && part[1].ariaSelected === "false" && !part[0].ariaChecked && part[1].querySelector(".pick-box .i-minus"));
  part[1].click(); await frame();
  check("a pick does not give it to all", got.at(-1).join() === "part,b,true" && panel().querySelectorAll("[role=option]")[1].ariaSelected === "true" && !panel().querySelector(".i-minus"));
  key("Escape");
  // a digit picks its entry while nothing is typed, and is a letter like any other after that
  const d = button(20, 120, () => picker(d, { label: "Of", items: [{ value: null, label: "None", key: "0" }, { value: "a", label: "A 1", key: "1" }, { value: "b", label: "B", key: "2" }], onpick: (v) => got.push(["digit", v]) }));
  press(d); await frame();
  check("a digit is not taken", key("2").defaultPrevented && got.at(-1).join() === "digit,b" && !panel());
  press(d); await frame();
  await type("1");
  check("a digit picks while something is typed", !key("2").defaultPrevented && panel() && words().join() === "A 1" && !panel().querySelector(".pick-key"));
  key("Escape");
  d.remove();
  press(b); await frame();
  await type("Bug");
  check("New offered for a name there is", !words().some((w) => w.startsWith("New")));
  await type("Docs");
  check("New offered", words().join() === "New: Docs");
  key("Enter");
  check("New picked", got.at(-1).join() === "new,Docs" && !panel());
  b.remove();
}

async function late() {
  const asked = [];
  const b = button(20, 60, () => picker(b, { label: "Pull request", onpick() {},
    items: async (t) => { asked.push(t); if (t === "bad") throw new Error("no list"); await sleep(t === "slow" ? 400 : 10); return [{ value: t, label: `Found ${t}` }]; } }));
  press(b);
  check("it says it is loading", panel().textContent.includes("Loading"));
  await sleep(60);
  check("filled when it comes", at() === "Found ");
  await type("slow"); await sleep(200);
  await type("fast"); await sleep(600);
  check("a late answer over a newer one", at() === "Found fast");
  await type("x"); await type("xy"); await sleep(300);
  check("asked at every key", asked.join() === ",slow,fast,xy");
  await type("bad"); await sleep(300);
  check("a list that did not come is said", panel().querySelector("c-notice")?.textContent.includes("no list"));
  key("Escape");
  b.remove();
}

// a property (kit/property.js) and the list opened at it
async function property() {
  const got = [], b = button(0, 0);
  const put = (props) => { const p = el("c-property", { label: "Status", style: "position:fixed;left:20px;top:80px;width:260px", ...props }); document.getElementById("view").append(p); return p; };
  let p = put({ key: "S", value: ["Chore"], list: () => ({ items: few, value: "c", onpick: (v) => got.push(v) }) });
  check("a property says its name, what it is and its key", p.button.ariaLabel === "Status, Chore" && p.button.title === "Status (S)" && p.textContent === "StatusChore");
  press(p.button); await sleep(50);
  const l = panel().getBoundingClientRect();
  check("the list at the property", at() === "Chore" && p.expanded && (phone || l.top >= p.getBoundingClientRect().bottom));
  key("ArrowUp"); key("ArrowUp"); key("Enter");
  check("picked at a property", got.join() === "a" && !p.expanded && document.activeElement === p.button);
  p.value = [];
  check("a property with nothing", p.textContent === "StatusNone" && p.querySelector(".prop-none"));
  p.remove();
  p = put({ bare: true, icon: "issue", onopen: () => got.push("open") });
  p.button.click();
  check("a bare one", p.textContent === "Status" && got.at(-1) === "open" && !panel());
  p.remove();
  p = put({ fixed: true, value: "Today" });
  check("a fixed one is no button", !p.querySelector("button") && p.textContent === "StatusToday");
  p.remove();
  // a symbol alone, for one thing and for several that differ
  const dot = (c) => el("span", { style: `width:12px;height:12px;border-radius:50%;background:${c}` });
  p = put({ style: "position:fixed;left:20px;top:80px", compact: true, icon: "issue", key: "S", value: ["Todo", dot("red")] });
  check("compact: its mark alone, the words in the title", p.textContent === "" && !p.querySelector(".icon") && p.button.title === "Status: Todo (S)" && p.button.ariaLabel === "Status, Todo");
  p.value = ["Urgent", el("span", { text: "!!!" })];
  check("compact: a mark's letters are not said", p.button.title === "Status: Urgent (S)" && p.button.ariaLabel === "Status, Urgent");
  check("compact: as small as a symbol", p.getBoundingClientRect().width <= 44);
  p.value = [];
  check("compact: its icon for nothing", p.querySelector(".i-issue") && p.button.title === "Status: None (S)");
  p.update({ mixed: true, value: ["red", "green", "blue", "navy"].map(dot), list: () => ({ items: few, some: ["a", "c"], onpick: (v) => got.push(v) }) });
  check("mixed: three marks and the word", p.button.children.length === 3 && p.button.ariaLabel === "Status, Mixed");
  // marks may be letters: beside each other, never one on the next
  const marks = [...p.button.children].map((c) => c.getBoundingClientRect());
  check("mixed: no mark lies on another", marks.slice(1).every((r, i) => r.left >= marks[i].right));
  p.button.click(); await sleep(50);
  const row = (n) => panel().querySelectorAll("[role=option]")[n];
  check("mixed: a dash at what some have, a tick at none", [0, 1, 2].map((n) => Boolean(row(n).querySelector(".i-minus"))).join() === "true,false,true" && !panel().querySelector(".i-check") && row(0).ariaChecked === "mixed");
  key("Enter");
  check("mixed: a pick is for all", got.at(-1) === "a" && !panel());
  p.remove();
  picker(b, { label: "Labels", items: few, many: true, value: ["c"], some: ["a"], onpick: (...a) => got.push(a.join()) });
  row(0).click();
  check("several, one that some had: given to all", got.at(-1) === "a,true" && row(0).querySelector(".i-check"));
  row(0).click();
  check("and taken from all", got.at(-1) === "a,false" && !row(0).querySelector(".icon"));
  key("Escape");
  b.remove();
}

// a menu whose lines lead to a menu or a list of their own
async function into() {
  const got = [], b = button(innerWidth - 80, 60);
  const menus = () => document.querySelectorAll(".c-menu"), here = () => document.activeElement.textContent;
  const inside = (e) => { const r = e.getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; };
  let all = 0;
  const show = () => menu(b, [{ label: "Open", hint: "Ctrl O", onpick: () => got.push("open") }, { label: "Sort", hint: "A to Z", onpick() {} },
    { label: "Move to", items: () => [{ label: "Left", onpick: () => got.push("left") }, { label: "Right", onpick: () => got.push("right") }] },
    { label: "Status", list: () => ({ items: few, value: "c", onpick: (v) => got.push(v) }) }], { onclose: () => all++ });
  b.focus(); show();
  check("keys are key caps, and other words are words", [...menus()[0].querySelectorAll("kbd")].map((k) => k.textContent).join() === "Ctrl,O" && menus()[0].textContent.includes("A to Z"));
  key("ArrowRight");
  check("Right on a line that leads nowhere", menus().length === 1 && here().startsWith("Open"));
  key("ArrowDown"); key("ArrowDown"); key("ArrowRight"); await frame();
  check("Right goes into a menu", menus().length === 2 && here() === "Left" && inside(menus()[1]) && menus()[0].querySelector("[aria-expanded=true]")?.textContent === "Move to");
  key("ArrowLeft");
  check("Left goes back", menus().length === 1 && here() === "Move to" && !menus()[0].querySelector("[aria-expanded=true]"));
  key("ArrowRight"); await frame(); key("Escape");
  check("Esc closes one of them", menus().length === 1 && here() === "Move to");
  document.activeElement.click(); await frame(); key("ArrowDown"); document.activeElement.click();
  check("a pick closes both, once", !menus().length && got.join() === "right" && all === 1 && document.activeElement === b);
  show(); key("End"); key("ArrowRight"); await sleep(100);
  check("a list in a menu", panel() && at() === "Chore" && inside(panel()));
  key("ArrowLeft");
  check("Left goes back from a list", !panel() && here() === "Status");
  key("ArrowRight"); await sleep(50); await type("el"); key("ArrowLeft");
  check("Left in what is typed stays", Boolean(panel()));
  key("Enter");
  check("a pick in the list closes both", !panel() && !menus().length && got.at(-1) === "a" && document.activeElement === b);
  // the mouse
  const on = (n, m = 0) => menus()[m].querySelectorAll("button")[n].dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerType: "mouse" }));
  show(); on(2); await sleep(200);
  check("the mouse opens it", menus().length === 2 && here() === "Move to");
  const was = menus()[1];
  on(3); on(2); await sleep(250);
  check("a line crossed on the way does not close it", was.isConnected && menus().length === 2);
  on(0); await sleep(250);
  check("another line does", menus().length === 1 && here().startsWith("Open"));
  on(3); key("Escape"); await sleep(200);
  check("nothing opens after it is closed", !menus().length && !panel());
  b.remove();
}

// a select opens the kit's list; its own control stays the one that is read
async function select() {
  const got = [], put = (props) => { const s = el("c-select", { label: "Show", bare: true, style: "position:fixed;left:20px;top:80px", onchange: (e) => got.push(e.detail), ...props }); document.getElementById("view").append(s); return s; };
  const down = async (s) => { const e = new MouseEvent("mousedown", { bubbles: true, cancelable: true }); s.select.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })); s.select.dispatchEvent(e); await sleep(80); return e.defaultPrevented; };
  const options = [{ value: "", label: "All" }, { value: 1, label: "Unread", icon: "mail" }, { title: "More", options: [{ value: "s", label: "Starred" }, { value: "x", label: "Off", disabled: true }] }];
  let s = put({ options, value: "" });
  if (matchMedia("(pointer: coarse)").matches) { check("touch: the system's list", !await down(s) && !panel()); s.remove(); return; }
  check("a press opens the kit's list, not the system's", await down(s) && panel() && at() === "All" && panel().textContent.includes("More"));
  key("s"); field().value = "s"; field().dispatchEvent(new Event("input", { bubbles: true })); await frame();
  check("a letter goes to its entry, and none is left out", at() === "Starred" && words().length === 4);
  key("Enter");
  check("picked: said once, and the control has it", got.join() === "s" && s.value === "s" && s.select.value === "s" && !panel() && document.activeElement === s.select);
  key("ArrowDown"); await sleep(50);
  check("an arrow opens it at what is picked", at() === "Starred");
  key("Enter");
  check("the same again is no change", got.length === 1);
  await down(s); await down(s);
  check("a second press closes it", !panel());
  await down(s); key("ArrowUp"); key("Enter");
  check("a number stays what the control says", got.at(-1) === "1" && s.querySelector(".face.i-mail"));
  s.remove();
  s = put({ options, value: "", compact: true, icon: "filter" });
  check("compact: a symbol, its words in the tooltip", s.getBoundingClientRect().width <= 44 && s.querySelector(".i-filter") && s.select.title === "Show: All" && s.select.ariaLabel === "Show");
  s.disabled = true;
  await down(s);
  check("a disabled one opens nothing", !panel());
  s.remove();
}

try { for (const t of [places, keys, several, late, property, into, select]) await t(); } catch (e) { bad.push(`stopped: ${e.stack ?? e}`); }
parent.postMessage({ said, bad }, "*");

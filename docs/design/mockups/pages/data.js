// Made-up pages: a family doing up a house. Nobody and nothing in here is real
"use strict";

// little pictures drawn here, standing in for photos
const svg = (w, h, body) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="xMidYMid slice">${body}</svg>`)}`;
const hills = (sky, a, b, c, sun = "#fff") => svg(1200, 700, `<rect width="1200" height="700" fill="${sky}"/><circle cx="880" cy="190" r="70" fill="${sun}" opacity=".85"/><path d="M0 430 Q300 260 620 420 T1200 360 V700 H0z" fill="${a}"/><path d="M0 520 Q260 400 560 520 T1200 470 V700 H0z" fill="${b}"/><path d="M0 610 Q400 520 760 620 T1200 580 V700 H0z" fill="${c}"/>`);
const room = (wall, floor, a, b) => svg(1200, 800, `<rect width="1200" height="800" fill="${wall}"/><rect y="590" width="1200" height="210" fill="${floor}"/><rect x="90" y="330" width="560" height="270" rx="8" fill="${a}"/><path d="M90 430h560M276 330v270M463 330v270" stroke="${wall}" stroke-width="6"/><rect x="70" y="308" width="600" height="26" rx="6" fill="${b}"/><rect x="150" y="90" width="230" height="150" rx="6" fill="#dcebf5"/><path d="M265 90v150M150 165h230" stroke="#fff" stroke-width="10"/><rect x="780" y="190" width="250" height="410" rx="10" fill="${b}"/><path d="M780 340h250" stroke="${wall}" stroke-width="6"/><circle cx="560" cy="120" r="44" fill="#f0c65a"/><path d="M560 0v80" stroke="#555" stroke-width="5"/><path d="M450 308q10-60 40-60t40 60z" fill="${floor}"/><path d="M490 250q-30-50 0-80q30 30 0 80" fill="#4d8a5c"/>`);
const tiles = (a, b, c) => { let s = ""; for (let y = 0; y < 6; y++) for (let x = 0; x < 9; x++) s += `<rect x="${x * 134 - (y % 2) * 67}" y="${y * 134}" width="126" height="126" rx="6" fill="${[a, b, a, c][(x * 3 + y * 5) % 4]}"/>`; return svg(1200, 800, `<rect width="1200" height="800" fill="#e8e4da"/>${s}`); };
const plan = svg(1200, 800, `<rect width="1200" height="800" fill="#fbfbf8"/><g fill="none" stroke="#1D4470" stroke-width="8"><path d="M120 120h960v560H120zM620 120v230M620 460v220M120 420h330M560 420h60"/></g><g fill="none" stroke="#1D4470" stroke-width="3"><path d="M450 420a110 110 0 0 1 110 -110M160 150h300v70H160zM460 150h120v70H460z"/><circle cx="220" cy="185" r="20"/><circle cx="280" cy="185" r="20"/><rect x="700" y="480" width="300" height="140" rx="14"/></g><g font-family="Arial" font-size="30" fill="#1D4470"><text x="300" y="320">Kitchen</text><text x="800" y="300">Living room</text><text x="250" y="570">Hall</text></g>`);
const PICS = { hills: hills("#cfe0ee", "#9bb8cc", "#5f8aa5", "#2f5d78", "#fdf3d0"), dusk: hills("#f3cdb0", "#c98f86", "#8a5d73", "#473a5a", "#fff0c9"), wood: hills("#dfeadf", "#a5c4a5", "#5f8f6b", "#2c5a43", "#fffbe0"), sea: hills("#d5ecf2", "#8cc3cf", "#4a9bb0", "#e6d3a7", "#fff"), kitchen: room("#f1ece2", "#c9a377", "#3f6a58", "#2c4a5e"), bath: room("#e4eef2", "#9fb4bd", "#ffffff", "#6d98a8"), office: room("#efe6e0", "#8d6b52", "#b9654a", "#4a3b35"), tilesGreen: tiles("#3f7d67", "#5a9a82", "#2f6552"), tilesBlue: tiles("#4c7ea6", "#76a3c4", "#dfe9f0"), tilesSand: tiles("#dcc9a6", "#c9ad7e", "#efe3cb"), plan };
const PHOTOS = Object.keys(PICS);

const at = (k, id, more = {}) => ({ t: OBJ, at: { k, ...(k === "date" ? { d: id } : { id }), ...more } });
const seeded = (n) => () => (n = (n * 16807) % 2147483647) / 2147483647;

function madeUp() {
  const B = block;
  // ---- the rooms and the jobs: two databases that point at each other ----
  const rooms = makeDb({ id: "rooms", title: "Rooms", icon: "🚪", parent: "house", order: 2, section: "private" }, [
    { id: "name", name: "Name", type: "title" },
    { id: "floor", name: "Floor", type: "select", options: [{ id: "g", name: "Ground", color: "yellow" }, { id: "u", name: "Upstairs", color: "blue" }] },
    { id: "jobs", name: "Jobs", type: "relation", target: "jobs", back: "room" },
    { id: "spent", name: "Cost", type: "rollup", relation: "jobs", prop: "cost", fn: "sum", format: "euro" },
    { id: "pct", name: "Done", type: "rollup", relation: "jobs", prop: "status", fn: "percent", format: "bar" },
    { id: "area", name: "m²", type: "number" }], [newView("table", { id: "rt", name: "All rooms", calc: { spent: "sum" } }), newView("gallery", { id: "rg", name: "Pictures", cover: "page", hidden: ["jobs"] })]);
  const RM = {};
  for (const [k, t, f, a, ic, cv] of [["ki", "Kitchen", "g", 18, "🍳", "kitchen"], ["ba", "Bathroom", "u", 9, "🛁", "bath"], ["st", "Study", "u", 12, "📚", "office"], ["ga", "Garden", "g", 85, "🌱", "wood"], ["ha", "Hall", "g", 7, "🚪", "tilesSand"]]) { addPage({ id: `r-${k}`, kind: "row", db: "rooms", title: t, icon: ic, cover: cv, cells: { floor: f, area: a, jobs: [] }, no: rooms.rows.length + 1, made: "2026-10-04", by: "m", blocks: [B("text", `Notes about the ${t.toLowerCase()}.`)] }); rooms.rows.push(`r-${k}`); RM[k] = `r-${k}`; }

  const S = { idea: "s1", todo: "s2", doing: "s3", wait: "s4", done: "s5" };
  const jobs = makeDb({ id: "jobs", title: "Jobs", icon: "🛠️", parent: "house", order: 1, section: "private" }, [
    { id: "name", name: "Job", type: "title" },
    { id: "status", name: "Status", type: "status", options: [{ id: "s1", name: "Idea", color: "grey", group: "To do" }, { id: "s2", name: "To do", color: "red", group: "To do" }, { id: "s3", name: "Doing", color: "blue", group: "In progress" }, { id: "s4", name: "Waiting", color: "yellow", group: "In progress" }, { id: "s5", name: "Done", color: "green", group: "Done" }] },
    { id: "who", name: "Who", type: "person" },
    { id: "when", name: "When", type: "date" },
    { id: "room", name: "Room", type: "relation", target: "rooms", back: "jobs" },
    { id: "cost", name: "Cost", type: "number", format: "euro" },
    { id: "tags", name: "Tags", type: "multi", options: [{ id: "t1", name: "Buy", color: "orange" }, { id: "t2", name: "Trade", color: "purple" }, { id: "t3", name: "Ourselves", color: "green" }, { id: "t4", name: "Permit", color: "pink" }] },
    { id: "vat", name: "With VAT", type: "formula", formula: 'round(prop("Cost") * 1.21, 2)', format: "euro" },
    { id: "left", name: "Days left", type: "formula", formula: 'if(prop("Status") == "Done", "–", dateBetween(prop("When"), now(), "days"))' }], [
    newView("table", { id: "jt", name: "All jobs", calc: { cost: "sum", name: "count" }, hidden: ["left"], widths: { name: 250 } }),
    newView("board", { id: "jb", name: "By status", group: "status", hidden: ["vat", "left", "status"] }),
    newView("calendar", { id: "jc", name: "Calendar", date: "when", hidden: ["vat", "left", "tags", "room", "cost", "when"] }),
    newView("timeline", { id: "jl", name: "Timeline", date: "when", scale: "week", hidden: ["vat", "left", "tags"] }),
    newView("table", { id: "jm", name: "Still to pay", filter: { op: "and", of: [{ col: "cost", op: ">", val: 200 }, { col: "status", op: "is not", val: ["s5"] }] }, sorts: [{ col: "cost", desc: true }], hidden: ["left", "tags"], calc: { cost: "sum", vat: "sum" } })]);
  jobs.templates = [{ id: "tp1", name: "Work by a trade", icon: "🧰", cells: { tags: ["t2"], status: "s2" }, blocks: [B("h3", "Quotes"), B("table", "", { head: true, rows: [["Who", "Price", "From"].map(T), [[], [], []], [[], [], []]] }), B("h3", "Before they come"), B("todo", "Clear the room"), B("todo", "Switch off the water"), B("todo", "Tell the neighbours")] }];
  const J = [["Choose the worktop", "s5", ["m"], ["2026-11-20", "2026-11-28"], "ki", 0, ["t3"]], ["Order the cupboards", "s5", ["d"], ["2026-12-01"], "ki", 4280, ["t1"]], ["Tile the back wall", "s3", ["d", "m"], ["2026-12-21", "2026-12-29"], "ki", 640, ["t1", "t3"]], ["Fit the sink", "s4", ["j"], ["2027-01-07"], "ki", 310, ["t2"]], ["New sockets by the window", "s2", ["j"], ["2027-01-04", "2027-01-05"], "ki", 450, ["t2"]], ["Paint the ceiling", "s2", ["m"], ["2027-01-09", "2027-01-10"], "ki", 85, ["t3"]], ["Find out why the shower drips", "s3", ["d"], ["2026-12-24"], "ba", 40, ["t3"]], ["Replace the bath seal", "s2", ["d"], ["2026-12-30"], "ba", 18, ["t1", "t3"]], ["Heated towel rail", "s1", [], null, "ba", 260, ["t1"]], ["Shelves over the desk", "s5", ["m"], ["2026-12-12", "2026-12-13"], "st", 120, ["t3"]], ["Desk lamp", "s2", ["l"], ["2026-12-28"], "st", 65, ["t1"]], ["Permit for the shed", "s4", ["d"], ["2026-12-15", "2027-01-15"], "ga", 145, ["t4"]], ["Shed foundations", "s1", ["d", "j"], ["2027-02-08", "2027-02-12"], "ga", 700, ["t2"]], ["Plant the hedge", "s1", ["l", "m"], ["2027-02-20"], "ga", 220, ["t1", "t3"]], ["Sand the stairs", "s2", ["d"], ["2027-01-16", "2027-01-18"], "ha", 95, ["t3"]], ["Coat hooks", "s5", ["l"], ["2026-12-05"], "ha", 24, ["t1"]]];
  J.forEach(([t, s, who, d, r, cost, tags], i) => {
    const id = `j-${i + 1}`;
    addPage({ id, kind: "row", db: "jobs", title: t, cells: { status: s, who, when: d && { a: d[0], b: d[1] }, room: [RM[r]], cost, tags }, no: i + 1, made: "2026-11-02", by: i % 2 ? "m" : "d", blocks: i === 2 ? [B("text", [{ t: "Start at the window and work towards the door, so the cut tiles end up behind the fridge." }]), B("h3", "What we need"), B("todo", "12 boxes of green tiles", { checked: true }), B("todo", "Grout, light grey"), B("todo", "Spacers, 2 mm", { checked: true }), B("callout", [{ t: "Let the primer dry a whole day first.", b: true }], { icon: "⏳", tone: "yellow" }), B("image", "The green ones, in the end", { pic: "tilesGreen", w: 62 })] : [] });
    jobs.rows.push(id);
    find(RM[r]).cells.jobs.push(id);
  });

  // ---- a list of five thousand ----
  const inv = makeDb({ id: "box", title: "What is in which box", icon: "📦", order: 5, section: "private" }, [
    { id: "name", name: "Thing", type: "title" }, { id: "box", name: "Box", type: "number" }, { id: "kind", name: "Kind", type: "select", options: ["Books", "Tools", "Kitchen", "Clothes", "Toys", "Papers"].map((n, i) => ({ id: `k${i}`, name: n, color: COLORS[i + 1] })) }, { id: "keep", name: "Keep", type: "check" }, { id: "worth", name: "Worth", type: "number", format: "euro" }, { id: "packed", name: "Packed", type: "date" }], [newView("table", { id: "bt", calc: { worth: "sum", name: "count", keep: "filled" } }), newView("table", { id: "bg", name: "By kind", group: "kind" })]);
  const rnd = seeded(7), A = ["Blue", "Old", "Small", "Wooden", "Spare", "Heavy", "Folding", "Second", "Good", "Round"], N = ["bowl", "atlas", "drill bits", "scarf", "puzzle", "folder", "pan", "novel", "clamp", "jumper", "train set", "letters", "jug", "cookbook", "torch", "gloves"];
  for (let i = 1; i <= 5000; i++) { const id = `b${i}`; pages.set(id, { id, kind: "row", db: "box", title: `${A[Math.floor(rnd() * 10)]} ${N[Math.floor(rnd() * 16)]}`, icon: "", cells: { box: 1 + Math.floor(rnd() * 80), kind: `k${Math.floor(rnd() * 6)}`, keep: rnd() > .35, worth: Math.round(rnd() * 90), packed: { a: addDays("2026-09-01", Math.floor(rnd() * 90)) } }, no: i, made: "2026-09-01", by: "l", blocks: [], section: "private", order: i, comments: [] }); inv.rows.push(id); }

  const books = makeDb({ id: "books", title: "Reading together", icon: "📖", order: 0, section: "shared", sharedBy: "l" }, [
    { id: "name", name: "Title", type: "title" }, { id: "state", name: "State", type: "status", options: [{ id: "a", name: "Wish", color: "grey", group: "To do" }, { id: "b", name: "Reading", color: "blue", group: "In progress" }, { id: "c", name: "Read", color: "green", group: "Done" }] }, { id: "by", name: "Writer", type: "text" }, { id: "stars", name: "Stars", type: "number" }], [newView("gallery", { id: "kg", cover: "page", size: "m" }), newView("list", { id: "kl" }), newView("board", { id: "kb", group: "state" })]);
  [["The Long Garden", "b", "A. Verhoef", null, "wood"], ["Salt and Slate", "c", "I. Marsh", 4, "sea"], ["Nine Winters", "c", "P. Oyelaran", 5, "hills"], ["How Bread Works", "b", "T. Lindqvist", null, "dusk"], ["A Map of Small Things", "a", "R. Castellane", null, "tilesBlue"], ["The Night Ferry", "a", "J. Aldous", null, "tilesSand"]].forEach(([t, s, by, n, cv], i) => { addPage({ id: `k-${i}`, kind: "row", db: "books", title: t, cover: cv, cells: { state: s, by, stars: n }, no: i + 1, section: "shared", blocks: [] }); books.rows.push(`k-${i}`); });

  // ---- pages ----
  addPage({ id: "quotes", title: "Quotes from the tilers", icon: "🧾", parent: "house", order: 3, at: 200, blocks: [B("table", "", { head: true, rows: [["Who", "Price", "Can start"], ["Van Dalen", "€1,180", "12 January"], ["Mosaic & Son", "€940", "2 February"], ["Ourselves", "€640", "Now"]].map((r) => r.map(T)) }), B("text", [{ t: "Decided " }, at("date", "2026-12-20"), { t: " with " }, at("person", "m"), { t: ": we do it ourselves. The job is on " }, at("page", "house"), { t: "." }])] });
  addPage({ id: "colours", title: "Colours", icon: "🎨", parent: "house", order: 4, blocks: [B("text", "Three we keep coming back to."), B("image", "", { pic: "tilesGreen", w: 100, col: { g: "cc", i: 0 } }), B("image", "", { pic: "tilesBlue", w: 100, col: { g: "cc", i: 1 } }), B("image", "", { pic: "tilesSand", w: 100, col: { g: "cc", i: 2 } })] });

  const house = addPage({ id: "house", title: "Doing up the house", icon: "🏡", cover: "hills", order: 0, fav: true, at: 4, by: "m", blocks: [
    B("callout", [{ t: "The kitchen has to be usable by " }, at("date", "2027-01-15"), { t: ". Everything else can wait." }], { icon: "🎯", tone: "blue" }),
    B("h2", "Where we are"),
    B("text", [{ t: "The cupboards are in. " }, at("person", "d"), { t: " is tiling, and " }, { t: "the sink comes after that", b: true }, { t: ", because the plumber needs the wall finished. See " }, at("page", "quotes"), { t: " for what a tiler " }, { t: "would have", i: true }, { t: " cost." }]),
    B("h3", "This week", { col: { g: "c1", i: 0 } }),
    B("todo", "Collect the last box of tiles", { checked: true, col: { g: "c1", i: 0 } }),
    B("todo", "Prime the wall by the window", { checked: true, col: { g: "c1", i: 0 } }),
    B("todo", "Tile up to the hood", { col: { g: "c1", i: 0 } }),
    B("todo", [{ t: "Ask Jonas about the sockets", cm: "cm1" }], { col: { g: "c1", i: 0 } }),
    B("image", "Mara's drawing of the kitchen", { pic: "kitchen", w: 100, col: { g: "c1", i: 1 } }),
    B("h2", "What is left to do"),
    B("db", "", { db: "jobs", view: "jb", views: ["jb", "jt", "jc", "jl"] }),
    B("h2", "Good to know"),
    B("toggle", "Where to switch things off", { open: true }),
    B("bullet", [{ t: "Water: ", b: true }, { t: "under the stairs, the red tap" }], { lv: 1 }),
    B("bullet", [{ t: "Power: ", b: true }, { t: "the grey box in the hall" }], { lv: 1 }),
    B("bullet", "Kitchen is switch 4", { lv: 2 }),
    B("toggle", "Phone numbers", { open: false }),
    B("text", "Plumber, electrician, and the shop with the good tiles.", { lv: 1 }),
    B("quote", "Measure twice, and then ask Mara to measure."),
    B("file", "", { name: "Kitchen plan.pdf", size: "1.2 MB", kind: "pdf", open: true }),
    B("page", "", { page: "quotes" }), B("page", "", { page: "colours" }),
    B("text")] });
  house.comments = [{ id: "cm1", quote: "Ask Jonas about the sockets", list: [{ by: "m", t: "He can only come on the 4th.", at: "yesterday" }, { by: "d", t: "That works, the wall will be done.", at: "2 h ago" }] }];
  // earlier versions, newest first, worked back from the page
  const v = [house.blocks.map((b) => ({ ...b }))];
  const older = (f) => v.push(f(v.at(-1).map((b) => ({ ...b }))));
  older((l) => { l[2] = { ...l[2], text: [{ t: "The cupboards are in. " }, at("person", "d"), { t: " starts tiling tomorrow, and " }, { t: "the sink comes after that", b: true }, { t: ", because the plumber needs the wall finished." }] }; l[5] = { ...l[5], checked: false }; return l; });
  older((l) => l.filter((b) => !(b.type === "quote" || (b.type === "todo" && plain(b.text).startsWith("Ask Jonas")))));
  older((l) => { l[0] = { ...l[0], text: T("The kitchen has to be usable by the end of January.") }; l.splice(3, 0, B("text", "We are still thinking about hiring a tiler.")); return l; });
  older((l) => l.filter((b) => !["toggle", "file", "image"].includes(b.type) && !b.lv));
  older((l) => l.slice(0, 3));
  house.versions = v.map((blocks, i) => ({ blocks, by: ["m", "d", "m", "d", "m", "m"][i], day: ["2026-12-24", "2026-12-24", "2026-12-23", "2026-12-20", "2026-12-20", "2026-11-02"][i], time: ["18:42", "09:15", "21:03", "20:31", "11:08", "19:55"][i], title: house.title }));

  addPage({ id: "trip", title: "Easter by the sea", icon: "⛵", cover: "sea", order: 1, at: 95, fav: true, blocks: [
    B("text", [{ t: "Four days, two families, one small boat." }]), B("toc"),
    B("h2", "Getting there"), B("number", "Train to the coast, 9:12 from platform 4"), B("number", "Ferry at 13:00"), B("number", "Jonas meets us with the car"),
    B("h2", "Where we stay"), B("bookmark", "", { url: "https://example.org/harbour-house", title: "The Harbour House", about: "Six beds, a stove and a view of the boats. Dogs are welcome.", site: "example.org", pic: "sea" }),
    B("video", "Last year, before the rain", { pic: "dusk", len: "0:42" }),
    B("audio", "", { name: "Lena sings on the ferry.m4a", len: "1:18" }),
    B("h2", "Packing"), B("todo", "Rain coats"), B("todo", "The good torch", { checked: true }), B("todo", "Cards"),
    B("h2", "What it costs"), B("code", 'nights = 4\nper_night = 118\nferry = 2 * 31.50   # there and back\n\ntotal = nights * per_night + ferry\nprint("Each family:", total / 2)', { lang: "Python" }), B("text")] });
  addPage({ id: "meals", title: "What we eat this week", icon: "🥘", order: 2, at: 1500, blocks: [B("bullet", "Monday: lentil soup"), B("bullet", "Tuesday: pasta with the last tomatoes"), B("bullet", "Wednesday: whatever Lena wants"), B("divider"), B("h3", "Buy"), B("todo", "Lentils"), B("todo", "Bread"), B("text")] });
  const L = ["We walked to the end of the pier and back before anyone else was up.", "Rain all day, so we sorted the box of letters from the attic.", "The hedge has grown a hand since August.", "Lena finished the puzzle and hid the last piece until dinner.", "Tried the new bread. Better with less yeast."];
  const long = [];
  for (let d = 0; d < 1000; d++) { const day = addDays("2024-03-31", d); if (Number(day.slice(8)) === 1) long.push(B("h2", new Date(toMs(day)).toLocaleDateString("en-GB", { month: "long", year: "numeric", timeZone: "UTC" }))); long.push(B("h3", sayDay(day, { near: false, year: true }))); long.push(B("text", L[d % 5])); long.push(B(d % 3 ? "bullet" : "todo", L[(d * 3 + 2) % 5])); }
  addPage({ id: "diary", title: "House diary", icon: "📓", order: 3, at: 2900, blocks: long });
  addPage({ id: "empty", title: "", order: 4, at: 4000 });
  addPage({ id: "walks", title: "Walks from the door", icon: "🥾", order: 1, section: "shared", sharedBy: "j", at: 3300, blocks: [B("text", "Pick one and add how long it took you."), B("bullet", "Round the lake, 5 km"), B("bullet", "Up to the chapel, 8 km"), B("text")] });
  addPage({ id: "old", title: "Old budget", icon: "💰", order: 9, trash: "2026-12-19", blocks: [B("text", "Superseded.")] });
  addPage({ id: "old2", title: "Paint ideas from spring", icon: "🖌️", order: 9, trash: "2026-12-11", parent: "house" });
  recent = ["house", "trip", "jobs", "diary", "box"];
  undoStack.length = 0;
}

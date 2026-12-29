// A number as Excel writes it by its format code: 0.00%, #,##0;[Red]-#,##0,
// d mmm yyyy, [h]:mm, # ?/?. Its words are English, as the app's are; a date
// that Excel writes by the system's region has the order of this one's.
"use strict";

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const COLOURS = { black: "#000000", blue: "#0000ff", cyan: "#00ffff", green: "#00ff00", magenta: "#ff00ff", red: "#ff0000", white: "#ffffff", yellow: "#ffff00" };
const DAY = 86_400_000;

// the region's own short date: "m/d/yyyy", "dd/mm/yyyy", "yyyy-mm-dd"
export function regional(locale) {
  const parts = new Intl.DateTimeFormat(locale, { year: "numeric", month: "numeric", day: "numeric", calendar: "gregory", numberingSystem: "latn" }).formatToParts(new Date(Date.UTC(2001, 1, 3, 12)));
  return parts.map(({ type, value }) => (type === "year" ? "yyyy" : type === "month" ? "m".repeat(value.length) : type === "day" ? "d".repeat(value.length) : value.replace(/[^\s./-]/g, ""))).join("").trim() || "yyyy-mm-dd";
}

const BUILT = { 0: "General", 1: "0", 2: "0.00", 3: "#,##0", 4: "#,##0.00", 5: "$#,##0_);($#,##0)", 6: "$#,##0_);[Red]($#,##0)", 7: "$#,##0.00_);($#,##0.00)", 8: "$#,##0.00_);[Red]($#,##0.00)",
  9: "0%", 10: "0.00%", 11: "0.00E+00", 12: "# ?/?", 13: "# ??/??", 15: "d-mmm-yy", 16: "d-mmm", 17: "mmm-yy", 18: "h:mm AM/PM", 19: "h:mm:ss AM/PM", 20: "h:mm", 21: "h:mm:ss",
  37: "#,##0_);(#,##0)", 38: "#,##0_);[Red](#,##0)", 39: "#,##0.00_);(#,##0.00)", 40: "#,##0.00_);[Red](#,##0.00)", 41: '_(* #,##0_);_(* (#,##0);_(* "-"_);_(@_)', 42: '_($* #,##0_);_($* (#,##0);_($* "-"_);_(@_)',
  43: '_(* #,##0.00_);_(* (#,##0.00);_(* "-"??_);_(@_)', 44: '_($* #,##0.00_);_($* (#,##0.00);_($* "-"??_);_(@_)', 45: "mm:ss", 46: "[h]:mm:ss", 47: "mm:ss.0", 48: "##0.0E+0", 49: "@" };
/// The code of a format known by its number alone; null for one of another
/// language's Excel, which we don't know
export function built(id, date) {
  if (id === 14) return date;
  if (id === 22) return `${date} h:mm`;
  return BUILT[id] ?? null;
}

// as Excel's General: at most 11 digits, or as many letters as there is room for
export function general(v, most = 11) {
  if (v === 0) return "0";
  const a = Math.abs(v), sign = v < 0 ? "-" : "", room = Math.max(1, most);
  const short = (s) => (s.includes(".") ? s.replace(/\.?0+$/, "") : s);
  const small = a < 1e-4 ? short(a.toFixed(12)) : "";
  if (small && small.length <= Math.min(11, room) && Number(small) === Number(a.toPrecision(12))) return sign + small;
  const whole = Math.floor(a).toString().length;
  if (a >= 1e11 || small || whole > room) {
    const [m, e] = a.toExponential(Math.max(0, Math.min(5, room - 6))).split("e");
    return `${sign}${short(m)}E${e[0]}${e.slice(1).padStart(2, "0")}`;
  }
  return sign + short(a.toFixed(Math.max(0, Math.min(9, room - whole - 1))));
}

// A code cut in its parts once: [{ when, colour, parts, ... }]
const TOKEN = /\[([^\]]*)\]|"([^"]*)"|\\(.)|_(.)|\*(.)|(General)|(AM\/PM|A\/P)|(y+|m+|d+|h+|s+)|(\.0+(?=[^0#?]|$))|(E[+-])|([0#?]+)|([\s\S])/gi;
function section(text) {
  const parts = [];
  let when = null, colour = null, date = false, sub = 0;
  for (const [all, box, quoted, plain, space, fill, gen, half, clock, , exp, digits, other] of text.matchAll(TOKEN)) {
    if (box !== undefined) {
      const cond = /^(<=|>=|<>|<|>|=)\s*(-?\d+(?:\.\d+)?)$/.exec(box), numbered = /^color\s*(\d+)$/i.exec(box);
      if (cond) when = [cond[1], Number(cond[2])];
      else if (Object.hasOwn(COLOURS, box.toLowerCase())) colour = COLOURS[box.toLowerCase()];
      else if (numbered) colour = null;
      else if (/^(h+|m+|s+)$/i.test(box)) { parts.push({ is: "all", of: box[0].toLowerCase(), n: box.length }); date = true; }
      else if (box[0] === "$") { const sign = box.slice(1).split("-")[0]; if (sign) parts.push({ is: "text", text: sign }); }
      else return null;
    } else if (quoted !== undefined) parts.push({ is: "text", text: quoted });
    else if (plain !== undefined) parts.push({ is: "text", text: plain });
    else if (space !== undefined) parts.push({ is: "text", text: " " });
    else if (fill !== undefined) parts.push({ is: "fill" });
    else if (gen) parts.push({ is: "general" });
    else if (half) { parts.push({ is: "half", short: half.length === 3 }); date = true; }
    else if (clock) { parts.push({ is: "clock", of: clock[0].toLowerCase(), n: clock.length }); date = true; }
    else if (exp) parts.push({ is: "exp", plus: exp[1] === "+" });
    else if (digits) parts.push({ is: "digits", text: digits });
    else if (other === "@") parts.push({ is: "all text" });
    else if (all[0] === "." && all.length > 1) { parts.push({ is: "point" }, { is: "digits", text: all.slice(1) }); sub = Math.max(sub, all.length - 1); }
    else if (other === ".") parts.push({ is: "point" });
    else if (other === ",") parts.push({ is: "comma" });
    else if (other === "%") parts.push({ is: "percent" });
    else if (other === "/") parts.push({ is: "slash" });
    else parts.push({ is: "text", text: other ?? all });
  }
  if (date) {
    // m beside hours or seconds is minutes, else months
    const clocks = parts.filter((p) => p.is === "clock" || p.is === "all");
    clocks.forEach((p, i) => { if (p.of === "m" && (clocks[i - 1]?.of === "h" || clocks[i + 1]?.of === "s")) p.of = "min"; });
    for (let i = 0; i < parts.length; i++) {
      const p = parts[i];
      if (p.is === "point" && parts[i + 1]?.is === "digits") { const s = [...parts.slice(0, i)].reverse().find((q) => q.is === "clock" || q.is === "all"); if (s?.of === "s") { parts.splice(i, 2, { is: "parts", n: Math.min(3, parts[i + 1].text.length) }); continue; } }
      if (["point", "comma", "slash", "percent"].includes(p.is)) parts[i] = { is: "text", text: { point: ".", comma: ",", slash: "/", percent: "%" }[p.is] };
      else if (p.is === "digits") parts[i] = { is: "text", text: p.text };
    }
    return { when, colour, date, parts, half: parts.some((p) => p.is === "half"), sub: Math.max(0, ...parts.filter((p) => p.is === "parts").map((p) => p.n)) };
  }
  return { when, colour, date, parts };
}

function sections(code) {
  const out = [""];
  for (let i = 0, quoted = false, box = false; i < code.length; i++) {
    const c = code[i];
    if (c === "\\" && !quoted) { out[out.length - 1] += c + (code[++i] ?? ""); continue; }
    if (c === '"') quoted = !quoted; else if (!quoted && c === "[") box = true; else if (c === "]") box = false;
    if (c === ";" && !quoted && !box) out.push(""); else out[out.length - 1] += c;
  }
  return out.slice(0, 4);
}

// digits put into places: "0" always there, "?" a space, "#" only where there is one
function filled(places, digits) {
  let out = "", at = digits.length;
  for (let i = places.length - 1; i >= 0; i--) {
    if (at > 0) out = digits[--at] + out;
    else if (places[i] === "0") out = `0${out}`; else if (places[i] === "?") out = ` ${out}`;
  }
  return digits.slice(0, at) + out;
}
const thousands = (s) => { const lead = /^\s*/.exec(s)[0]; return lead + s.slice(lead.length).replace(/\B(?=(\d{3})+(?!\d))/g, ","); };

// Numbers rounded as they are read: half goes up, 1.005 is that and not a little less
function fixed(v, n) {
  const shown = Number(v.toPrecision(15));
  if (shown >= 1e21 || n > 30) return shown.toLocaleString("en", { useGrouping: false, maximumFractionDigits: 20, minimumFractionDigits: Math.min(20, n) });
  const [m, e = "0"] = shown.toExponential().split("e"), up = Math.round(Number(`${m}e${Number(e) + n}`));
  return n && up < 1e21 && Number.isSafeInteger(up) ? ((s) => `${s.slice(0, -n)}.${s.slice(-n)}`)(String(up).padStart(n + 1, "0")) : shown.toFixed(Math.min(n, 100));
}

function number(s, v) {
  const { parts } = s;
  let by = 1;
  for (const p of parts) if (p.is === "percent") by *= 100;
  const slash = parts.findIndex((p) => p.is === "slash"), exp = parts.findIndex((p) => p.is === "exp"), point = parts.findIndex((p) => p.is === "point");
  if (slash > 0) return fraction(s, v, slash);
  // before the point, after it, and of the exponent
  const spots = parts.map((p, i) => (p.is !== "digits" ? null : exp >= 0 && i > exp ? "exp" : point >= 0 && i > point ? "after" : "before"));
  const places = (of) => parts.filter((p, i) => spots[i] === of).map((p) => p.text).join("");
  const before = places("before"), after = places("after"), last = spots.lastIndexOf("before");
  let group = false;
  parts.forEach((p, i) => {
    if (p.is !== "comma") return;
    // between places it parts the thousands; after the last it divides by one
    if (i < last && spots.slice(0, i).includes("before")) group = true;
    else if (spots.slice(0, i).some(Boolean) && !(spots.slice(i).some((x) => x === "after") && !spots.slice(0, i).includes("before"))) by /= 1000;
  });
  let a = Math.abs(v) * by, e = 0;
  if (exp >= 0) {
    const step = Math.max(1, before.length);
    if (a) { e = Math.floor(Math.log10(a) + 1e-12); e = step > 1 ? Math.floor(e / step) * step : e; a /= 10 ** e; if (Number(fixed(a, after.length)) >= 10 ** step) { e += step; a /= 10 ** step; } }
  }
  const [whole, rest = ""] = fixed(a, after.length).split(".");
  let left = filled(before, whole === "0" ? "" : whole);
  if (group) left = thousands(left);
  // zeros at the end that no "0" asks for
  let right = rest, k = after.length;
  while (k > 0 && after[k - 1] !== "0" && right[k - 1] === "0") { right = right.slice(0, k - 1) + (after[k - 1] === "?" ? " " : "") + right.slice(k); k--; }
  // the digits before the point stand where their places do, words between them kept
  let out = "", used = 0, placed = false, gone = 0;
  const count = parts.filter((p, i) => spots[i] === "before").length;
  const plainLeft = count > 1 && parts.some((p, i) => p.is === "text" && i > spots.indexOf("before") && i < last) && !group;
  parts.forEach((p, i) => {
    if (p.is === "text") out += p.text;
    else if (p.is === "fill") out += "\0";
    else if (p.is === "percent") out += "%";
    else if (p.is === "general") out += general(Math.abs(v));
    else if (p.is === "point") out += (before ? "" : whole === "0" ? "" : whole) + (right.trim() || after.includes("0") || !after ? "." : ".");
    else if (p.is === "exp") out += `E${e < 0 ? "-" : p.plus ? "+" : ""}${filled(places("exp"), String(Math.abs(e)))}`;
    else if (spots[i] === "after") { out += right.slice(gone, gone + p.text.length); gone += p.text.length; }
    else if (spots[i] === "before") {
      if (!plainLeft) { if (!placed) out += left; placed = true; return; }
      used++;
      const later = parts.filter((q, j) => spots[j] === "before" && j > i).reduce((n, q) => n + q.text.length, 0), end = left.length - later;
      out += used === 1 ? left.slice(0, Math.max(0, end)) : left.slice(Math.max(0, end - p.text.length), Math.max(0, end));
    }
  });
  return out;
}

function fraction(s, v, slash) {
  const { parts } = s, a = Math.abs(v);
  let above = slash - 1;
  while (above >= 0 && parts[above].is !== "digits") above--;
  const lower = parts[slash + 1];
  const own = lower?.is === "digits" ? null : Number(parts.slice(slash + 1).map((p) => p.text ?? "").join("").trim());
  const mixed = parts.slice(0, Math.max(0, above)).some((p) => p.is === "digits"), whole = mixed ? Math.floor(a) : 0, f = a - whole;
  if (above < 0 || (own !== null && !(own > 0))) return null;
  let top = 0, under = own ?? 1;
  if (own) top = Math.round(f * own);
  else {
    const most = 10 ** Math.min(4, lower.text.length) - 1;
    let best = Infinity;
    for (let d = 1; d <= most; d++) { const n = Math.round(f * d), off = Math.abs(f - n / d); if (off < best - 1e-12) { best = off; top = n; under = d; if (off < 1e-12) break; } }
  }
  const carried = mixed && top === under ? 1 : 0, none = mixed && (top === 0 || carried);
  let out = "";
  parts.forEach((p, i) => {
    if (p.is === "text") out += own && i > slash ? "" : p.text;
    else if (p.is === "fill") out += "\0";
    else if (i === slash) out += none ? " " : "/";
    else if (i === above) out += none ? " ".repeat(p.text.length) : filled(p.text, String(top));
    else if (p.is === "digits" && i < above) out += whole + carried || none ? String(whole + carried) : filled(p.text, "");
    else if (p.is === "digits") out += none ? " ".repeat(p.text.length) : String(under).padEnd(p.text.length);
  });
  return own ? out + (none ? "" : String(own)) : out;
}

// a day by its number: from 1900, with the 29 February it never had, or from 1904
function moment(v, s, from1904) {
  const unit = s.sub ? 10 ** (3 - s.sub) : s.parts.some((p) => (p.is === "clock" || p.is === "all") && p.of === "s") ? 1000 : 1;
  const ms = Math.round((v * DAY) / unit) * unit, days = Math.floor(ms / DAY), t = ms - days * DAY;
  const time = { h: Math.floor(t / 3_600_000), min: Math.floor(t / 60_000) % 60, s: Math.floor(t / 1000) % 60, ms: t % 1000, all: ms };
  if (!from1904 && (days === 60 || days === 0)) return { ...time, y: 1900, m: days ? 1 : 0, d: days ? 29 : 0, day: days ? 3 : 6 };
  const d = new Date(from1904 ? Date.UTC(1904, 0, 1 + days) : Date.UTC(1899, 11, (days < 60 ? 31 : 30) + days));
  return { ...time, y: d.getUTCFullYear(), m: d.getUTCMonth(), d: d.getUTCDate(), day: from1904 || days > 60 ? d.getUTCDay() : (days + 6) % 7 };
}
function dated(s, v, from1904) {
  if (v < 0 || v >= (from1904 ? 2_957_004 : 2_958_466)) return null;
  const at = moment(v, s, from1904), two = (n) => String(n).padStart(2, "0");
  let out = "";
  for (const p of s.parts) {
    if (p.is === "text") out += p.text;
    else if (p.is === "fill") out += "\0";
    else if (p.is === "half") out += p.short ? (at.h < 12 ? "A" : "P") : at.h < 12 ? "AM" : "PM";
    else if (p.is === "parts") out += `.${String(at.ms).padStart(3, "0").slice(0, p.n)}`;
    else if (p.is === "all") out += String(Math.floor(at.all / { h: 3_600_000, m: 60_000, min: 60_000, s: 1000 }[p.of])).padStart(p.n, "0");
    else if (p.is === "clock") {
      const hour = s.half ? at.h % 12 || 12 : at.h;
      out += p.of === "y" ? (p.n <= 2 ? two(at.y % 100) : String(at.y)) : p.of === "d" ? [at.d, two(at.d), DAYS[at.day].slice(0, 3), DAYS[at.day]][Math.min(p.n, 4) - 1]
        : p.of === "m" ? (p.n === 5 ? MONTHS[at.m][0] : [at.m + 1, two(at.m + 1), MONTHS[at.m].slice(0, 3), MONTHS[at.m]][Math.min(p.n, 4) - 1])
          : ((n) => (p.n > 1 ? two(n) : String(n)))({ h: hour, min: at.min, s: at.s }[p.of]);
    }
  }
  return out;
}

const HOLDS = { "<": (a, b) => a < b, ">": (a, b) => a > b, "=": (a, b) => a === b, "<=": (a, b) => a <= b, ">=": (a, b) => a >= b, "<>": (a, b) => a !== b };

/// `code` made ready: `f(value)` answers { text, colour, general }, the text
/// with \0 where Excel fills up the cell's width, null for what isn't
/// understood or can't be written so (a date before the first)
export function format(code, from1904 = false) {
  const all = sections(code).map(section);
  if (all.some((s) => s === null) || code.length > 1000) return () => null;
  const words = all.length === 4 ? all[3] : all.length && all[all.length - 1].parts.some((p) => p.is === "all text") ? all[all.length - 1] : null;
  const numbers = all.filter((s) => s !== words || (all.length === 1 && !s.parts.some((p) => p.is === "all text")));
  const own = numbers.some((s) => s.when);
  return (v) => {
    if (typeof v === "string") {
      if (!words || !words.parts.some((p) => p.is === "all text" || p.is === "text")) return { text: v, colour: words?.colour ?? null };
      return { text: words.parts.map((p) => (p.is === "all text" ? v : p.is === "text" ? p.text : p.is === "fill" ? "\0" : "")).join(""), colour: words.colour };
    }
    if (!numbers.length) return { text: general(v), colour: null, general: true };
    let s = null, bare = false;
    if (own) {
      s = numbers.find((x) => x.when && HOLDS[x.when[0]](v, x.when[1])) ?? numbers.find((x, i) => !x.when && (i > 0 || numbers.length === 1)) ?? numbers.find((x) => !x.when) ?? null;
      if (!s) return { text: "\0#", colour: null };
    } else if (v > 0 || numbers.length === 1 || (v === 0 && numbers.length < 3)) s = numbers[0];
    else if (v < 0) { s = numbers[1]; bare = true; } else s = numbers[2];
    if (s.date) { const text = dated(s, v, from1904); return text === null ? { text: "\0#", colour: null } : { text, colour: s.colour, day: v >= 1 && s.parts.some((p) => p.is === "clock" && (p.of === "y" || p.of === "d")) }; }
    if (s.parts.length === 1 && s.parts[0].is === "general") return { text: general(v), colour: s.colour, general: true };
    const text = number(s, v);
    if (text === null) return null;
    // a number shown as nothing but zeros has no sign
    const minus = v < 0 && !bare && !(own && s.when && s.when[1] <= 0 && s.when[0][0] === "<") && (/[1-9]/.test(text) || s.parts.some((p) => p.is === "general"));
    return { text: minus ? `-${text}` : text, colour: s.colour };
  };
}

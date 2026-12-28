// A kept card's or identity's value as one field of a form takes it: a date
// in the field's own order, the entry of a list that says the same. Pure but
// for reading the field; what goes in comes from the app after a press
{
const plain = (s) => String(s ?? "").normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
const languages = (lang) => [...new Set([lang, "en"].filter(Boolean))];
const shown = (code, lang) => { try { return new Intl.DisplayNames([lang], { type: "region", fallback: "none" }).of(code); } catch { return undefined; } };
const LETTERS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"];

/** A country kept as a name or as two letters: its letters, and its names in the page's language and in English */
function country(kept, lang) {
  let code = /^[a-z]{2}$/i.test(kept) ? kept.toUpperCase() : null;
  for (const l of languages(lang)) if (!code) code = LETTERS.flatMap((a) => LETTERS.map((b) => a + b)).find((c) => plain(shown(c, l)) === plain(kept)) ?? null;
  return { code, names: code ? languages(lang).map((l) => shown(code, l)).filter(Boolean) : [] };
}
const months = (m, lang) => languages(lang).flatMap((l) => ["long", "short"].map((month) => { try { return new Intl.DateTimeFormat(l, { month, timeZone: "UTC" }).format(Date.UTC(2020, m - 1, 1)); } catch { return ""; } }));

// what an entry of a list may say to be the one meant
function ways(role, v, lang) {
  if (role === "expiryMonth") return v.month && [v.month, String(Number(v.month)), ...months(Number(v.month), lang)];
  if (role === "expiryYear") return v.year && [v.year, v.year.slice(-2)];
  if (role === "expiry") return v.month && v.year && [`${v.month}/${v.year}`, `${v.month}/${v.year.slice(-2)}`, `${v.year}-${v.month}`];
  if (role === "country" && v.country) { const c = country(v.country, lang); return [v.country, c.code, ...c.names].filter(Boolean); }
  return v[role] && [v[role]];
}

/** The value for a field, or null to leave it: `f` is { tag, type, hint, max, options: [{ value, text }] } */
function detail(role, v, f, lang = "en") {
  if (f.tag === "select") {
    const say = (ways(role, v, lang) || []).map(plain).filter(Boolean);
    const month = role === "expiryMonth" && Number(v.month);
    const o = f.options.find((o) => say.includes(plain(o.text)) || say.includes(plain(o.value)))
      ?? (month ? f.options.find((o) => Number.parseInt(o.text, 10) === month) : null); // "08 - August"
    return o ? o.value : null;
  }
  if (role === "expiry") {
    if (!v.month || !v.year) return null;
    if (f.type === "month") return `${v.year}-${v.month}`;
    const long = /y{4}|j{4}|a{4}|\d{4}/i.test(f.hint) && !(f.max > 0 && f.max < 7);
    return f.max === 4 ? v.month + v.year.slice(-2) : `${v.month}/${long ? v.year : v.year.slice(-2)}`;
  }
  if (role === "expiryMonth") return v.month ?? null;
  if (role === "expiryYear") return !v.year ? null : f.max === 2 || (/\b(yy|jj|aa)\b/i.test(f.hint)) ? v.year.slice(-2) : v.year;
  if (role === "country" && v.country) {
    const c = country(v.country, lang);
    return f.max === 2 ? c.code : /^[a-z]{2}$/i.test(v.country) ? c.names[0] ?? v.country : v.country;
  }
  return v[role] ?? null;
}
globalThis.commonty = { ...globalThis.commonty, detail };
}

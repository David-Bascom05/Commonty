// A mail relay in memory, for tests: SMTP as far as outside.js speaks it. What it
// took is in `got`.
const utf8 = new TextEncoder();

// `r.says(line)` may answer a line in its own way; null cuts the line
export function relay() {
  const r = { got: [], open: 0, says: () => undefined, before: async () => {} };
  r.connect = (to, how) => {
    r.open += 1;
    r.to = to;
    r.how = how;
    let out, had = '', data = null, mail = null;
    const readable = new ReadableStream({ start(c) { out = c; } });
    const put = (s) => { if (s === null) { try { out.close(); } catch { /* closed */ } } else out.enqueue(utf8.encode(`${s}\r\n`)); };
    put('220 stand-in');
    const line = async (l) => {
      if (data !== null) {
        if (l !== '.') { data += `${l.startsWith('.') ? l.slice(1) : l}\r\n`; return; }
        const whole = { ...mail, data };
        data = null;
        const own = r.says('.', whole);
        if (own === undefined || own === null || own.startsWith('2')) r.got.push(whole);
        await r.before(whole);
        put(own === undefined ? `250 OK id=1abcde-${String(r.got.length).padStart(6, '0')}-XX` : own);
        return;
      }
      const own = r.says(l);
      if (own !== undefined) { put(own); return; }
      if (l.startsWith('EHLO')) put('250-stand-in\r\n250 AUTH PLAIN');
      else if (l.startsWith('AUTH PLAIN ')) { r.login = atob(l.slice(11)); put('235 ok'); }
      else if (l.startsWith('MAIL FROM:')) { mail = { from: l.slice(11, -1), to: [] }; put('250 ok'); }
      else if (l.startsWith('RCPT TO:')) { mail.to.push(l.slice(9, -1)); put('250 ok'); }
      else if (l === 'DATA') { data = ''; put('354 go on'); }
      else if (l === 'QUIT') put(null);
      else put('500 what?');
    };
    const writable = new WritableStream({
      async write(b) {
        had += Buffer.from(b).toString('latin1');
        for (let at; (at = had.indexOf('\r\n')) >= 0;) { const l = had.slice(0, at); had = had.slice(at + 2); await line(l); }
      },
    });
    return { readable, writable, close: async () => {} };
  };
  return r;
}

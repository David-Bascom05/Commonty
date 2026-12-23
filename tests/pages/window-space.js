// Pages in a shared space shows only that space's pages, never the person's own, and what the
// app could not take from another device is said under the tree. Needs Playwright; not in CI yet.
const { chromium } = require('playwright');
const http = require('http'), fs = require('fs'), path = require('path');
const root = path.join(__dirname, '../../app/web');
const srv = http.createServer((q, r) => { let f = path.join(root, decodeURIComponent(q.url.split('?')[0])); if (f.endsWith('/')) f += 'index.html';
  fs.readFile(f, (e, d) => { if (e) { r.writeHead(404); r.end(); return; } const t = { js: 'text/javascript', css: 'text/css', svg: 'image/svg+xml', woff2: 'font/woff2', html: 'text/html' }[f.split('.').pop()] || 'application/octet-stream'; r.writeHead(200, { 'content-type': t }); r.end(d); }); });
srv.listen(0, async () => {
  const port = srv.address().port;
  const b = await chromium.launch(); const pg = await b.newPage({ viewport: { width: 1400, height: 800 } });
  let bad = false; const fail = (m) => { console.log('FAIL', m); bad = true; };
  pg.on('pageerror', (e) => console.log('ERR', e.message));
  await pg.addInitScript(() => {
    const tree = [{ id: 'a', title: 'My private plan', parent: null, section: 'private' }, { id: 's', title: 'Family trip', parent: null, section: 'fam' }];
    window.__TAURI__ = { core: { invoke: async (cmd, args) => {
      if (cmd === 'status') return { setUp: true, unlocked: true, username: 'david', account: {}, apps: ['pages'], organisations: true, settings: { apps: {}, space: 'fam' } };
      if (cmd === 'org') return { spaces: [{ id: null, title: 'David', kind: 'own', sections: ['pages'] }, { id: 'fam', title: 'Bascom family', kind: 'family', sections: ['pages'] }], current: 'fam' };
      if (cmd === 'pages') { const a = args.action;
        if (a.do === 'open') return { tree, spaces: [], problems: ['x/0000000000000099 (an update) not a Pages object (its header is missing or wrong)'] };
        if (a.do === 'read') return { title: tree.find((n) => n.id === a.page).title, blocks: [] };
        if (a.do === 'search') return { hits: [{ id: 'a', title: 'My private plan', section: 'private', snippet: '' }, { id: 's', title: 'Family trip', section: 'fam', snippet: '' }] };
        return {}; }
      return {}; } }, event: { listen: async () => () => {} } };
  });
  await pg.goto(`http://localhost:${port}/`); await pg.waitForTimeout(800);
  await pg.evaluate(async () => { const s = await import('./space.js'); await s.loadSpaces(); const m = await import('./app.js'); m.go('pages', {}); });
  await pg.waitForSelector('.pages-side');
  const side = (await pg.locator('.pages-side').innerText()).toLowerCase();
  if (!side.includes('bascom family') || side.includes('private') || side.includes('my private plan')) fail('a shared space shows only its own section: ' + side);
  if (!side.includes('family trip')) fail('the space\'s own page is in its tree: ' + side);
  if (!side.includes('could not be taken')) fail('what could not be taken is said: ' + side);
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', { query: 'plan' }); });
  await pg.waitForSelector('.psearch');
  const hits = await pg.locator('.psearch').innerText();
  if (hits.includes('My private plan')) fail('a search in a space finds only its pages: ' + hits);
  await b.close(); srv.close(); process.exitCode = bad ? 1 : 0;
});

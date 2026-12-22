// Walks the Pages window against a stubbed app: sidebar, typing, Markdown shortcut, slash menu, Settings tab. Needs Playwright; writes screenshots to argv[2]. Not in CI yet.
const { chromium } = require('playwright');
const http = require('http'), fs = require('fs'), path = require('path');
const root = path.join(__dirname, '../../app/web');
const srv = http.createServer((q, r) => { let f = path.join(root, decodeURIComponent(q.url.split('?')[0])); if (f.endsWith('/')) f += 'index.html';
  fs.readFile(f, (e, d) => { if (e) { r.writeHead(404); r.end(); return; } const t = { js: 'text/javascript', css: 'text/css', svg: 'image/svg+xml', woff2: 'font/woff2', html: 'text/html' }[f.split('.').pop()] || 'application/octet-stream'; r.writeHead(200, { 'content-type': t }); r.end(d); }); });
srv.listen(0, async () => {
  const port = srv.address().port;
  const b = await chromium.launch(); const pg = await b.newPage({ viewport: { width: 1400, height: 800 } });
  pg.on('pageerror', e => console.log('ERR', e.message)); pg.on('console', m => m.type()==='error' && console.log('CONSOLE', m.text()));
  await pg.addInitScript(() => {
    const pagesData = { tree: [{id:'a',title:'Welcome',parent:null,section:'private'},{id:'b',title:'Reno plan',parent:'a',section:'private'},{id:'c',title:'Shared note',parent:null,section:'shared'}], spaces:[{id:'fam',title:'Bascom family'}] };
    const blocks = { a: [{id:'1',type:'h2',text:'Hello'},{id:'2',type:'text',text:'First line'},{id:'3',type:'todo',text:'Do it',checked:false}], b:[], c:[] };
    window.__sent = [];
    window.__TAURI__ = { core: { invoke: async (cmd, args) => {
      if (cmd === 'status') return { setUp:true, unlocked:true, username:'david', account:{}, apps:['pages'], settings:{apps:{}}, organisations:false };
      if (cmd === 'pages') { const a = args.action; window.__sent.push(a);
        if (a.do==='open') return { tree: pagesData.tree, spaces: pagesData.spaces };
        if (a.do==='read') return { title: pagesData.tree.find(n=>n.id===a.page).title, blocks: blocks[a.page] };
        if (a.do==='prefs_read') return { resume:true };
        if (a.do==='search') return { hits: [{ id:'a', title:'Welcome', section:'private', snippet:'…hello…' }] };
        if (a.do==='export') return { name:'Welcome.md', text:'# Welcome\n' };
        return {}; }
      return {}; } }, event: { listen: async () => () => {} } };
  });
  await pg.goto(`http://localhost:${port}/`); await pg.waitForTimeout(800);
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', {}); });
  await pg.waitForSelector('.pbody');
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages1.png' });
  // typing: markdown shortcut and enter
  const t = pg.locator('.blk .txt').nth(1); await t.click(); await pg.keyboard.press('End'); await pg.keyboard.press('Enter'); await pg.keyboard.type('- item'); 
  await pg.keyboard.press('Enter'); await pg.keyboard.type('/head'); await pg.waitForTimeout(100);
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages2.png' });
  await pg.keyboard.press('Enter'); await pg.keyboard.type('Big'); await pg.waitForTimeout(200);
  const blocks = await pg.evaluate(() => [...document.querySelectorAll('.blk')].map(e => e.className + ':' + e.textContent));
  const want = ['blk h2:Hello','blk text:First line','blk bullet:•item','blk h1:Big','blk todo:Do it'];
  if (JSON.stringify(blocks) !== JSON.stringify(want)) { console.log('FAIL blocks', blocks); process.exitCode = 1; }
  console.log(JSON.stringify(await pg.evaluate(() => window.__sent.filter(a=>a.do==='edit').flatMap(a=>a.edits.map(e=>(a.page ? e : {do:'NOPAGE'}))).map(e=>e.do))));
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', { query: 'hello' }); }); await pg.waitForSelector('.phit');
  await pg.click('.phit'); await pg.waitForSelector('.pbody');
  const dl = pg.waitForEvent('download'); await pg.click('text=Export'); const d = await dl;
  if (d.suggestedFilename() !== 'Welcome.md') { console.log('FAIL export', d.suggestedFilename()); process.exitCode = 1; }
  await pg.click('text=Delete'); if (!(await pg.locator('.c-popup').count())) { console.log('FAIL delete popup'); process.exitCode = 1; }
  await pg.keyboard.press('Escape');
  if (!(await pg.locator('text=Import Markdown').count())) { console.log('FAIL import button'); process.exitCode = 1; }
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('settings', {tab:'pages'}); }); await pg.waitForTimeout(300);
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages3.png' });
  if (!(await pg.locator('text=Back to Pages').count())) { console.log('FAIL settings'); process.exitCode = 1; }
  await b.close(); srv.close();
});

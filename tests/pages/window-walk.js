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
    const pagesData = { tree: [{id:'a',title:'Welcome',parent:null,section:'private'},{id:'b',title:'Reno plan',parent:'a',section:'private'},{id:'c',title:'Shared note',parent:null,section:'shared'},{id:'d',title:'Costs',parent:null,section:'private',kind:'database'}], spaces:[{id:'fam',title:'Bascom family'}] };
    const blocks = { a: [{id:'1',type:'h2',text:'Hello'},{id:'2',type:'text',text:'First line'},{id:'3',type:'todo',text:'Do it',checked:false}], b:[], c:[] };
    window.__sent = [];
    window.__TAURI__ = { core: { invoke: async (cmd, args) => {
      if (cmd === 'status') return { setUp:true, unlocked:true, username:'david', account:{}, apps:['pages'], settings:{apps:{}}, organisations:false };
      if (cmd === 'list_things') return [{ name: 'Trip/plan.pdf', namespace: null, size: 10, time: 1 }];
      if (cmd === 'photos') return { token: 't', first: { entries: [{ id: 'p1' }, { id: 'p2' }] } };
      if (cmd === 'pages') { const a = args.action; window.__sent.push(a);
        if (a.do==='open') return { tree: pagesData.tree, spaces: pagesData.spaces };
        if (a.do==='edit') { for (const e of a.edits) if (e.do==='mark') { const bl = blocks[a.page].find(q=>q.id===e.block); bl.spans = e.on ? [{text:bl.text.slice(0,e.start),marks:[]},{text:bl.text.slice(e.start,e.end),marks:[e.key]},{text:bl.text.slice(e.end),marks:[]}].filter(s=>s.text) : undefined; } return {}; }
        if (a.do==='read') return { title: pagesData.tree.find(n=>n.id===a.page).title, blocks: blocks[a.page] };
        if (a.do==='prefs_read') return { resume:true };
        if (a.do==='search') return { hits: [{ id:'a', title:'Welcome', section:'private', snippet:'…hello…' }] };
        if (a.do==='db_read') return { title:'Costs', icon:'', columns:[{id:'name',name:'Name',type:'text'},{id:'dt',name:'Due',type:'date'},{id:'c1',name:'Cost',type:'number'},{id:'c2',name:'Double',type:'formula'},{id:'s',name:'Status',type:'select',options:['todo','done']}], groups: a.group ? [{key:'todo',rows:['r1']},{key:'done',rows:['r2']}] : [], rows:[{id:'r1',cells:{name:'Tiles',c1:300,c2:600,dt:{date:Date.UTC(new Date().getUTCFullYear(),new Date().getUTCMonth(),5)}}},{id:'r2',cells:{name:'Paint',c1:40,c2:80}}] };
        if (a.do==='comment_list') return { threads: [{ id:'t1', block:null, resolved:false, replies:[{ device:'abcd', at: 1700000000000, text:'Looks good', mine:false }] }] };
        if (a.do==='history') return { versions: [{ peer: 1, counter: 5, at: 1700000100, count: 3 }, { peer: 1, counter: 1, at: 1700000000, count: 1 }] };
        if (a.do==='history_view') return { blocks: [{ id:'x', type:'h1', text:'Old title' }] };
        if (a.do==='export') return { name:'Welcome.md', text:'# Welcome\n' };
        return {}; }
      return {}; } }, event: { listen: async () => () => {} } };
  });
  await pg.goto(`http://localhost:${port}/`); await pg.waitForTimeout(800);
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', {}); });
  await pg.waitForSelector('.pbody');
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages1.png' });
  // typing: markdown shortcut and enter
  const t = pg.locator('.blk .txt').nth(1); await t.click(); await pg.keyboard.press('Home'); await pg.keyboard.press('Shift+End'); await pg.keyboard.press('Control+b'); await pg.waitForSelector('.blk .txt b');
  if ((await pg.locator('.blk .txt b').textContent()) !== 'First line') { console.log('FAIL bold'); process.exitCode = 1; }
  await pg.keyboard.press('Control+b'); await pg.waitForFunction(() => !document.querySelector('.blk .txt b'));
  await t.click(); await pg.keyboard.press('End'); await pg.keyboard.press('Enter'); await pg.keyboard.type('- item'); 
  await pg.keyboard.press('Enter'); await pg.keyboard.type('/head'); await pg.waitForTimeout(100);
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages2.png' });
  await pg.keyboard.press('Enter'); await pg.keyboard.type('Big'); await pg.waitForTimeout(200);
  const blocks = await pg.evaluate(() => [...document.querySelectorAll('.blk')].map(e => e.className + ':' + e.textContent));
  const want = ['blk h2:Hello','blk text:First line','blk bullet:•item','blk h1:Big','blk todo:Do it'];
  if (JSON.stringify(blocks) !== JSON.stringify(want)) { console.log('FAIL blocks', blocks); process.exitCode = 1; }
  console.log(JSON.stringify(await pg.evaluate(() => window.__sent.filter(a=>a.do==='edit').flatMap(a=>a.edits.map(e=>(a.page ? e : {do:'NOPAGE'}))).map(e=>e.do))));
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', { query: 'hello' }); }); await pg.waitForSelector('.phit');
  await pg.click('.phit'); await pg.waitForSelector('.pbody');
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', { page: 'd' }); }); await pg.waitForSelector('.dbtable');
  if ((await pg.locator('.dbtable tbody tr').count()) !== 2) { console.log('FAIL db rows'); process.exitCode = 1; }
  await pg.locator('.dbtable tbody tr').first().locator('input[aria-label="Cost"]').fill('350'); await pg.locator('.dbtable tbody tr').first().locator('input[aria-label="Cost"]').blur();
  await pg.waitForTimeout(100);
  if (!(await pg.evaluate(() => window.__sent.some((a) => a.do === 'db_edit' && a.edits[0].do === 'set_cell' && a.edits[0].value === 350)))) { console.log('FAIL db cell edit'); process.exitCode = 1; }
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages-db.png' });
  await pg.click('text=Board'); await pg.waitForSelector('.lane');
  if ((await pg.locator('.lane').count()) !== 3 || (await pg.locator('.card-b').count()) !== 2) { console.log('FAIL board', await pg.locator('.lane').count()); process.exitCode = 1; }
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages-board.png' });
  await pg.click('.dbmodes >> text=List'); await pg.waitForSelector('.dbrow');
  await pg.click('.dbmodes >> text=Gallery'); await pg.waitForSelector('.gcard');
  await pg.click('.dbmodes >> text=Calendar'); await pg.waitForSelector('.calgrid');
  if (!(await pg.locator('.calrow:has-text("Tiles")').count())) { console.log('FAIL calendar'); process.exitCode = 1; }
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages-calendar.png' });
  await pg.click('.dbmodes >> text=Timeline'); await pg.waitForSelector('.tlbar');
  if (!(await pg.locator('.tlbar:has-text("Tiles")').count())) { console.log('FAIL timeline'); process.exitCode = 1; }
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', { page: 'a' }); }); await pg.waitForSelector('.blk');
  await pg.click('text=Comments'); await pg.waitForSelector('.cthread');
  if (!(await pg.locator('.cthread:has-text("Looks good")').count())) { console.log('FAIL comments'); process.exitCode = 1; }
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages-comments.png' });
  await pg.click('.cpanel .dbx');
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', { page: 'b' }); }); await pg.waitForSelector('.tail');
  await pg.click('.tail'); await pg.keyboard.type('/file'); await pg.keyboard.press('Enter'); await pg.waitForSelector('.c-popup .fcard');
  await pg.click('.c-popup .fcard'); await pg.waitForSelector('.filecard .fcard:has-text("plan.pdf")');
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('pages', { page: 'a' }); }); await pg.waitForSelector('.blk');
  await pg.click('text=History'); await pg.waitForSelector('.hitem'); await pg.click('.hitem >> nth=1'); await pg.waitForSelector('.hblock');
  if (!(await pg.locator('.hblock:has-text("Old title")').count())) { console.log('FAIL history'); process.exitCode = 1; }
  await pg.keyboard.press('Escape');
  await pg.locator('.pt:has-text("Costs")').dragTo(pg.locator('.pt:has-text("Welcome")'));
  await pg.waitForFunction(() => window.__sent.some((a) => a.do === 'move_page' && a.page === 'd' && a.parent === 'a'));
  await pg.waitForSelector('.blk');
  const dl = pg.waitForEvent('download'); await pg.click('text=Export'); const d = await dl;
  if (d.suggestedFilename() !== 'Welcome.md') { console.log('FAIL export', d.suggestedFilename()); process.exitCode = 1; }
  await pg.click('text=Delete'); if (!(await pg.locator('.c-popup').count())) { console.log('FAIL delete popup'); process.exitCode = 1; }
  await pg.keyboard.press('Escape');
  if (!(await pg.locator('text=Import a folder').count())) { console.log('FAIL folder import button'); process.exitCode = 1; }
  if (!(await pg.locator('text=Import Markdown').count())) { console.log('FAIL import button'); process.exitCode = 1; }
  await pg.evaluate(async () => { const m = await import('./app.js'); m.go('settings', {tab:'pages'}); }); await pg.waitForTimeout(300);
  await pg.screenshot({ path: (process.argv[2] || '.') + '/pages3.png' });
  if (!(await pg.locator('text=Back to Pages').count())) { console.log('FAIL settings'); process.exitCode = 1; }
  await b.close(); srv.close();
});

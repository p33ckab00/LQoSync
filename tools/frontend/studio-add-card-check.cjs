// Synthetic fixture only: empty canvas, inline registration, secret lifecycle, and loaded state.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');
const assert=require('node:assert/strict'),fs=require('node:fs');
(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});
 const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-add-card';fs.mkdirSync(out,{recursive:true});let p;
 try{
  p=await browser.newPage({viewport:{width:1440,height:1000}});let saved=false,releaseSave,startedSave;const saveGate=new Promise(r=>releaseSave=r),saveStarted=new Promise(r=>startedSave=r);const writes=[],errors=[];
  p.on('pageerror',e=>errors.push(e.message));
  p.on('request',r=>{if(r.url().includes('/api/v1/')&&r.method()!=='GET'&&!r.url().endsWith('/session'))writes.push({url:r.url(),body:JSON.parse(r.postData()||'{}')});});
  await p.route('**/api/v1/topology',async r=>{const response=await r.fetch(),j=await response.json();Object.assign(j,{nodes:[],sources:[],flows:[],wan_candidates:[],collection:[],frontend_initialized:true});await r.fulfill({response,json:j});});
  await p.route('**/api/v1/routers',async r=>{
   if(r.request().method()==='POST'){startedSave();await saveGate;const response=await r.fetch();saved=response.ok();await r.fulfill({response});return;}
   const response=await r.fetch(),j=await response.json();j.routers=saved?j.routers.filter(x=>x.name==='C1-Router'):[];await r.fulfill({response,json:j});
  });
  await p.goto('http://127.0.0.1:19581');await p.getByLabel('Username',{exact:true}).fill('browser-test');await p.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);await p.getByRole('button',{name:'Sign in',exact:true}).click();
  await p.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
  // Add router is a floating action button, not a card on the canvas.
  const launcher=p.locator('.canvas-add-fab');await launcher.waitFor({timeout:5000});
  assert.equal(await p.locator('.canvas-node').count(),0);assert.equal(writes.length,0,'entry reads cached metadata only');
  assert.equal(await p.locator('.sankey-flow-card').count(),0);assert.equal(await launcher.evaluate(e=>!!e.closest('.canvas-layer')),false,'the FAB floats over the canvas');await p.screenshot({path:`${out}/add-card-empty.png`});
  await launcher.click();const card=p.locator('.canvas-inline-card');await card.waitFor();
  assert.equal(await p.locator('dialog[open]').count(),0,'Add router opens no dialog');
  assert.equal(await card.evaluate(e=>e.parentElement.classList.contains('canvas-layer')),true);
  await card.getByRole('button',{name:'Add router',exact:true}).click();await card.getByText('Use 1 to 64 letters, digits, dots, underscores, or hyphens.',{exact:true}).waitFor();assert.equal(writes.length,0,'invalid values never save');
  await card.getByLabel('Router name',{exact:true}).fill('C1-Router');await card.getByLabel('Address',{exact:true}).fill('192.0.2.199');await card.getByLabel('RouterOS user',{exact:true}).fill('reader');await card.getByLabel('Credential',{exact:true}).fill('C1-test-secret');
  await card.getByRole('button',{name:'Test draft connection',exact:true}).click();await card.getByRole('status').filter({hasText:'Draft test completed'}).waitFor();
  assert.equal(writes.length,1,'draft test does not save or enable');assert.equal(writes[0].body.job.kind,'draft_test');assert.equal(await card.getByLabel('Credential',{exact:true}).inputValue(),'');assert.ok(await card.locator('.studio-draft-test li').count()>0,'test stages and codes render');
  await p.screenshot({path:`${out}/add-card-test.png`});
  for(let i=0;i<5;i++)await p.getByRole('button',{name:'Zoom out',exact:true}).click();
  assert.equal(await card.locator('input').count(),0,'low zoom unmounts fields');await card.getByRole('button',{name:'Zoom to edit',exact:true}).click();
  assert.equal(await card.getByLabel('Router name',{exact:true}).inputValue(),'C1-Router','zoom retains the registration draft');
  await card.getByRole('status').filter({hasText:'Draft test completed'}).waitFor();
  await card.getByLabel('Credential',{exact:true}).fill('C1-save-secret');await card.getByRole('button',{name:'Add router',exact:true}).click();
  await saveStarted;assert.equal(await card.getByRole('button',{name:'Close card',exact:true}).isDisabled(),true);await p.keyboard.press('Escape');assert.equal(await card.isVisible(),true,'pending registration cannot close');releaseSave();
  await card.getByRole('heading',{name:'C1-Router',exact:true}).waitFor();await card.getByText('Disabled',{exact:true}).first().waitFor();
  await card.getByRole('button',{name:'Edit connection',exact:true}).waitFor();
  assert.equal(await p.locator('dialog[open]').count(),0);assert.equal(await p.locator('.inline-registration input[type=password]').count(),0,'save unmounts registration secret input');
  assert.equal(await p.locator('input').evaluateAll(es=>es.some(e=>/C1-(test|save)-secret/.test(e.value))),false,'no registration secret remains in the DOM');
  const create=writes.find(w=>w.url.endsWith('/routers'));assert.ok(create);assert.equal(create.body.edit.name,'C1-Router');assert.equal(create.body.edit.password,'C1-save-secret');assert.equal(create.body.edit.enabled??false,false);assert.equal(writes.length,2,'registration sends no source policy or enable request');
  await p.screenshot({path:`${out}/add-card-saved.png`});await p.keyboard.press('Escape');
  // The saved router is a card on the canvas at once: a dashed Distro card, disabled, no sources.
  await p.reload();const waiting=p.locator('.sankey-flow-card[data-pending]').filter({hasText:'C1-Router'});await waiting.waitFor();
  assert.match(await waiting.innerText(),/Disabled/);
  for(const width of [1440,768,390]){
   await p.setViewportSize({width,height:1000});await launcher.click();await card.waitFor();await card.getByLabel('Credential',{exact:true}).fill('C1-close-secret');
   const frame=await p.locator('.canvas-viewport').boundingBox(),box=await card.boundingBox();assert.ok(box.x>=frame.x&&box.x+box.width<=frame.x+frame.width+1);assert.ok(await card.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
   await card.getByLabel('Credential',{exact:true}).fill('');await card.locator('.canvas-inline-body').evaluate(e=>e.scrollTop=0);await p.screenshot({path:`${out}/add-card-${width}.png`});if(width!==768){await p.emulateMedia({colorScheme:'dark'});await p.screenshot({path:`${out}/add-card-${width}-dark.png`});await p.emulateMedia({colorScheme:'light'});}await card.getByLabel('Credential',{exact:true}).fill('C1-close-secret');
   await p.keyboard.press('Escape');await card.waitFor({state:'hidden'});assert.equal(await p.locator('input[type=password]').count(),0);
  }
  assert.deepEqual(errors,[]);console.log('PASS: inline Add router, test, disabled save, reload, zoom, validation, and secret cleanup');
 }catch(e){if(p)await p.screenshot({path:`${out}/add-card-failure.png`});throw e;}finally{await browser.close();}
})().catch(e=>{console.error(e);process.exit(1)});

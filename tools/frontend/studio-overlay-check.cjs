// Synthetic loopback fixture only. No production account, router, or shaping write.
// Checks the overlay fix pass (UX Phase 5, spec section 9): no control covers an other one.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const overlap=(a,b)=>a&&b&&a.x<b.x+b.width&&b.x<a.x+a.width&&a.y<b.y+b.height&&b.y<a.y+a.height;
(async()=>{
  const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});
  const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-overlay';fs.mkdirSync(out,{recursive:true});
  try{
    const page=await browser.newPage({viewport:{width:1440,height:1000},colorScheme:'light'});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.goto('http://127.0.0.1:19581');
    await page.getByLabel('Username',{exact:true}).fill('browser-test');
    await page.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);
    await page.getByRole('button',{name:'Sign in',exact:true}).click();
    await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
    const canvas=page.getByRole('region',{name:/^Topology canvas\./});
    const north=canvas.locator('.canvas-node[data-node-id="tm-node-wan-north"]');await north.waitFor();
    // 1. The WAN card head: the kind is not cut, and the cog covers no badge.
    assert.equal(await north.locator('.canvas-node-kind').evaluate(e=>e.scrollWidth<=e.clientWidth),true,'the kind "WAN" is not cut');
    const cog=await page.getByRole('button',{name:'Configure WAN North',exact:true}).boundingBox();
    for(const sel of ['.canvas-node-health','.canvas-node-auto'])
      assert.ok(!overlap(cog,await north.locator(sel).boundingBox()),`the cog covers ${sel}`);
    // Phase 1 minor: a click outside the status chips closes the status details.
    await page.locator('.studio-status-chip').click();
    const details=page.getByRole('region',{name:'Topology status'});await details.waitFor();
    await page.mouse.click(700,820);await details.waitFor({state:'hidden'});
    // 6. The canvas status text is not under the Add router button.
    await page.evaluate(()=>{const p=document.querySelector('.canvas-status');p.textContent='Rebalanced · 2 subscribers WAN South → WAN North';});
    assert.ok(!overlap(await page.locator('.canvas-status').boundingBox(),await page.locator('.canvas-add-fab').boundingBox()),'the status text is free');
    // 4. The stream details do not cover the card at the end of the stream.
    const ribbon=canvas.locator('path.sankey-ribbon[data-from="lqos"]').first();
    const to=await ribbon.getAttribute('data-to');
    await ribbon.click({force:true});
    const pop=page.getByRole('dialog',{name:'Stream details'});await pop.waitFor();
    assert.ok(!overlap(await pop.boundingBox(),await canvas.locator(`[data-node-id="${to}"]`).first().boundingBox()),'the stream details cover the next card');
    await page.keyboard.press('Escape');
    // 3. The LibreQoS step panel has one Close button.
    await page.getByRole('button',{name:/^Setup /}).first().click();
    await page.locator('.canvas-setup-step').filter({hasText:'LibreQoS'}).click();
    const lqos=page.getByRole('dialog',{name:'LibreQoS'});await lqos.waitFor();
    assert.equal(await lqos.getByRole('button',{name:'Close',exact:true}).count(),1,'one Close button');
    await page.keyboard.press('Escape');await lqos.waitFor({state:'hidden'});
    // 5. The Core editor keeps the Core card in view.
    await page.getByRole('button',{name:'Configure Core-01',exact:true}).click();
    await page.waitForTimeout(600);
    await page.screenshot({path:`${out}/overlay-core-editor.png`});
    assert.equal(await page.locator('.canvas-setup-panel').isVisible(),false,'the setup steps do not cover the editor');
    const core=await canvas.locator('.canvas-inline-card, .sankey-flow-card[data-kind="core"]').first().boundingBox();
    assert.ok(core&&core.x>=0&&core.y>=0&&core.x+core.width<=1440&&core.y+40<=1000,'the Core editor is in view');
    await page.keyboard.press('Escape');
    // 2. At 1280 x 720 the toolbar does not cover the Revision pill.
    await page.setViewportSize({width:1280,height:720});await page.waitForTimeout(400);
    await page.screenshot({path:`${out}/overlay-1280.png`});
    const pill=await page.locator('.canvas-evidence').first().boundingBox();
    for(const sel of ['.topology-head','.sankey-chips','.canvas-search, input[placeholder="Name, IP, or MAC"]'])
      assert.ok(!overlap(pill,await page.locator(sel).first().boundingBox()),`${sel} covers the Revision pill`);
    assert.deepEqual(errors,[]);
    console.log('studio-overlay-check: ok');
  }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exit(1);});

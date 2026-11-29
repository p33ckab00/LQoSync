// Synthetic loopback fixture only. No production account, router, or shaping write.
// Checks UX Phase 5: a down WAN card with the disabled look, the status line, and the one
// Rebalance icon (first click counts, second click runs).
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
(async()=>{
  const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});
  const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-failover';fs.mkdirSync(out,{recursive:true});
  try{
    const page=await browser.newPage({viewport:{width:1440,height:1000},colorScheme:'light'});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    const now=Math.floor(Date.now()/1000);
    // The summary from the service: WAN South is down and two subscribers moved off it.
    let check=null;
    await page.route('**/api/v1/topology',async r=>{
      const res=await r.fetch();const j=await res.json();
      j.writer='topology';j.mode='apply';
      for(const n of j.nodes)if(n.id==='tm-node-wan-south')n.wan_health={state:'unavailable',quality_percent:null,error:null,down_since:now-600,moved:2};
      if(check)j.rebalance=check;
      await r.fulfill({response:res,json:j});
    });
    const sent=[];
    await page.route('**/api/v1/topology/edits',async r=>{
      const body=r.request().postDataJSON();sent.push(body.edit);
      const apply=body.edit.apply;
      check={at:now+sent.length,revision:'0',applied:apply,moves:2,pairs:[['WAN South','WAN North',2]]};
      await r.fulfill({status:202,json:{key:body.key,state:'queued'}});
    });
    await page.route('**/api/v1/topology/operations/*',async r=>{
      const key=r.request().url().split('/').pop();
      await r.fulfill({json:{key,state:'saved',receipt:{key,state:'saved',base_revision:'0',revision:null,subject_id:null,error:null}}});
    });
    await page.goto('http://127.0.0.1:19581');
    await page.getByLabel('Username',{exact:true}).fill('browser-test');
    await page.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);
    await page.getByRole('button',{name:'Sign in',exact:true}).click();
    await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
    const canvas=page.getByRole('region',{name:/^Topology canvas\./});
    // The down WAN stays on the canvas with the disabled look and its down time.
    const south=canvas.locator('.canvas-node[data-node-id="tm-node-wan-south"]');await south.waitFor();
    assert.equal(await south.evaluate(e=>e.classList.contains('wan-down')),true,'disabled look');
    assert.match(await south.locator('.canvas-node-health').innerText(),/^Down since \d\d:\d\d$/);
    assert.equal(await south.locator('.wan-moved').innerText(),'2 subscribers moved');
    assert.match(await south.getAttribute('aria-label'),/WAN Down since \d\d:\d\d, 2 subscribers moved/);
    const north=canvas.locator('.canvas-node[data-node-id="tm-node-wan-north"]');
    assert.equal(await north.evaluate(e=>e.classList.contains('wan-down')),false);
    // The status details say since when and how many subscribers moved.
    await page.locator('.studio-status-chip').click();
    await page.getByRole('region',{name:'Topology status'}).getByText(/^WAN South down since \d\d:\d\d · 2 subscribers moved$/).waitFor();
    await page.keyboard.press('Escape');
    // The four old buttons are gone.
    for(const name of ['Rebalance all sources','Rebalance routing','Return subscribers to recovered WANs'])
      assert.equal(await page.getByRole('button',{name,exact:true}).count(),0,name);
    // One icon: the first click counts, the second click runs.
    const icon=page.getByRole('button',{name:'Rebalance',exact:true});
    await icon.click();
    await page.waitForFunction(()=>document.querySelector('.studio-rebalance')?.title==='Move 2 subscribers?',null,{timeout:15000});
    assert.equal(sent[0].kind,'wan.rebalance');assert.equal(sent[0].apply,false);
    await icon.click();
    await page.waitForFunction(()=>document.body.innerText.includes('Rebalanced · 2 subscribers WAN South → WAN North'),null,{timeout:15000});
    assert.equal(sent[1].apply,true);
    // A selected group card lights its whole path: up to the WAN and down to its Service card.
    await canvas.locator('.canvas-node[data-node-id="source:access-ppp"]').click();
    await page.waitForFunction(()=>document.querySelectorAll('path.sankey-ribbon.active[data-to="lqos"]').length>0,null,{timeout:15000});
    assert.ok(await canvas.locator('path.sankey-ribbon.active[data-to="tier:ppp"]').count()>0,'down to the Service card');
    assert.equal(await canvas.locator('path.sankey-ribbon.active[data-to="tier:dhcp"]').count(),0,'not the other service');
    await page.keyboard.press('Escape');
    await page.screenshot({path:`${out}/failover-1440.png`});
    assert.deepEqual(errors,[]);
    console.log('studio-failover-check: ok');
  }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exit(1);});

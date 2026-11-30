// Synthetic loopback fixture only. No production account, router, or shaping write.
// Checks the subscriber table (UX Phase 4A): Open subscribers on a Service card, the canvas
// search, the cells, the filter, stale live rates, an expired cursor, and narrow screens.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
(async()=>{
  const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});
  const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-subscriber-table';fs.mkdirSync(out,{recursive:true});
  try{
    const page=await browser.newPage({viewport:{width:1440,height:1000},colorScheme:'light'});
    const errors=[];page.on('pageerror',e=>errors.push(e.message));
    await page.goto('http://127.0.0.1:19581');
    await page.getByLabel('Username',{exact:true}).fill('browser-test');
    await page.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);
    await page.getByRole('button',{name:'Sign in',exact:true}).click();
    await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
    const canvas=page.getByRole('region',{name:/^Topology canvas\./});
    const tier=canvas.locator('.sankey-card[data-node-id="tier:ppp"]');await tier.waitFor();
    // A Service card opens the table of its subscribers.
    await tier.focus();await page.keyboard.press('Enter');
    const details=page.getByRole('dialog',{name:'PPPoE details'});await details.waitFor();
    await details.getByRole('button',{name:'Open subscribers',exact:true}).click();
    const panel=page.getByRole('region',{name:'Subscribers · PPPoE'});await panel.waitFor();
    const rows=panel.locator('tbody tr');await rows.nth(2).waitFor();
    assert.equal(await rows.count(),3,'three PPPoE subscribers');
    assert.equal(await panel.getByLabel('Filter subscribers',{exact:true}).evaluate(e=>e===document.activeElement),true,'the filter has the focus');
    assert.deepEqual(await panel.locator('thead th').allInnerTexts(),['Name','IP address','Profile','Distro','WAN','Speed','Speed source','Live','State','Schedule']);
    const cells=async name=>(await rows.filter({has:page.getByRole('button',{name:`Select ${name}`,exact:true})}).locator('th,td').allInnerTexts()).map(t=>t.trim());
    const a02=await cells('account-02');
    assert.deepEqual([a02[0],a02[1],a02[2],a02[3],a02[4],a02[5],a02[6],a02[8],a02[9]],['account-02','192.0.2.12','PPPoE access','Access-01','WAN North','100 / 50 Mbps','Profile name','Online','—']);
    assert.match(a02[7],/^\d+(\.\d)? Mbps$/,'a live rate from LibreQoS');
    const a04=await cells('account-04');
    assert.deepEqual([a04[1],a04[2],a04[4],a04[6],a04[7],a04[8]],['—','—','—','—','—','Offline'],'an offline subscriber has no address, path, speed source, or live rate');
    await page.screenshot({path:`${out}/subscriber-table-ppp.png`});
    // The filter finds a name; no match says so.
    const filter=panel.getByLabel('Filter subscribers',{exact:true});
    await filter.fill('account-03');await panel.getByText('1 subscriber',{exact:true}).waitFor();
    assert.equal(await rows.count(),1);
    await filter.fill('nomatch');await panel.getByText('No subscriber matches "nomatch".',{exact:true}).waitFor();
    assert.equal(await panel.locator('.subscriber-scroll').isVisible(),false,'no empty table');
    // Escape closes the panel; the opener (the card details) is gone, so the Service card gets the focus.
    await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});
    assert.equal(await page.evaluate(()=>document.activeElement?.getAttribute('data-node-id')),'tier:ppp','the focus returns to the Service card');
    // The canvas search finds a subscriber by IP address, over all services.
    const find=page.getByLabel('Find subscriber',{exact:true});
    await find.fill('192.0.2.16');await find.press('Enter');
    const found=page.getByRole('region',{name:'Subscribers · "192.0.2.16"'});await found.waitFor();
    await found.getByRole('button',{name:'Select client-06',exact:true}).waitFor();
    assert.equal(await found.locator('tbody tr').count(),1);
    await page.keyboard.press('Escape');await found.waitFor({state:'hidden'});
    assert.equal(await find.evaluate(e=>e===document.activeElement),true,'Escape returns the focus to the search');
    // A stale LibreQoS sample: the Live cells show "—", never 0 Mbps.
    await page.route('**/api/v1/topology/subscribers*',async r=>{const res=await r.fetch();const j=await res.json();for(const x of j.items)x.live_bps=null;await r.fulfill({response:res,json:j});});
    await find.press('Enter');await found.waitFor();await found.locator('tbody tr').first().waitFor();
    assert.deepEqual((await found.locator('tbody tr td:nth-child(8)').allInnerTexts()).map(t=>t.trim()),['—']);
    await page.keyboard.press('Escape');await page.unroute('**/api/v1/topology/subscribers*');
    // An expired cursor: the list loads again from its first page and says so.
    await page.route('**/api/v1/topology/subscribers*',async r=>{
      const url=new URL(r.request().url());
      if(url.searchParams.has('cursor')){await r.fulfill({status:409,body:''});return;}
      const res=await r.fetch();const j=await res.json();j.next_cursor='s~0~1';await r.fulfill({response:res,json:j});
    });
    await tier.focus();await page.keyboard.press('Enter');await details.getByRole('button',{name:'Open subscribers',exact:true}).click();
    await panel.waitFor();await panel.getByRole('button',{name:'Load more',exact:true}).click();
    await panel.getByText('The view changed. The list loads again from its first page.',{exact:true}).waitFor();
    await rows.nth(2).waitFor();
    await page.unroute('**/api/v1/topology/subscribers*');
    // Narrow screens: no sideways page scroll with the panel open.
    for(const width of [1440,768,390]){
      await page.setViewportSize({width,height:900});
      assert.ok(await page.evaluate(w=>document.scrollingElement.scrollWidth<=w,width),`no sideways scroll at ${width} px`);
      const box=await panel.boundingBox();assert.ok(box.x>=0&&box.x+box.width<=width+1,`the panel fits ${width} px`);
      await page.screenshot({path:`${out}/subscriber-table-${width}.png`});
    }
    await page.setViewportSize({width:1440,height:1000});
    // The subscriber card: speed, WAN, pin, profile, distro, plan, and the actions.
    const writes=[];
    page.on('request',r=>{if(r.url().endsWith('/api/v1/topology/proposals')&&r.method()==='POST')writes.push(JSON.parse(r.postData()).edit);});
    await panel.getByRole('button',{name:'Select account-03',exact:true}).click();
    const card=page.getByRole('region',{name:'Subscriber account-03'});await card.waitFor();
    for(const t of ['Download 100 Mbps · Upload 50 Mbps','Pinned to WAN South','PPPoE access','Access-01','Access 100'])
      await card.getByText(t,{exact:true}).waitFor();
    // The WAN line says why the subscriber is on it, and since when (UX Phase 4B).
    await card.getByText(/^WAN North · Failover from WAN South · since \d\d:\d\d$/).waitFor();
    await card.getByRole('button',{name:'Change or release pin',exact:true}).waitFor();
    await card.getByRole('button',{name:'Change plan',exact:true}).waitFor();
    // The Sankey fits above the panel: the path cards stay in view.
    {const top=(await panel.boundingBox()).y;
     for(const id of ['tm-node-wan-north','lqos','tier:ppp']){
       const b=await canvas.locator(`[data-node-id="${id}"]`).first().boundingBox();
       const v=await page.locator('.canvas-viewport').boundingBox();
       assert.ok(b.x>=v.x-1&&b.x+b.width<=v.x+v.width+1,`${id} is in view beside the open panel`);
       assert.ok(b.y+b.height<=top+1,`${id} is above the subscriber panel`);}}
    await page.screenshot({path:`${out}/subscriber-card.png`});
    // Pin: the existing review dialog sends one subscriber.pin edit.
    await panel.getByRole('button',{name:'Select account-02',exact:true}).click();
    const card2=page.getByRole('region',{name:'Subscriber account-02'});await card2.waitFor();
    await card2.getByRole('button',{name:'Pin to WAN',exact:true}).click();
    const change=page.getByRole('dialog',{name:/to a WAN$/});await change.waitFor();
    await change.getByLabel('WAN',{exact:true}).selectOption({label:'WAN South'});
    await change.getByRole('button',{name:'Review change',exact:true}).click();
    for(let i=0;i<50&&!writes.length;i++)await page.waitForTimeout(100);
    assert.deepEqual(writes[0],{kind:'subscriber.pin',subscriber_id:'tm-sub-0000000000000002',wan_node_id:'tm-node-wan-south'});
    await change.getByRole('button',{name:'Close',exact:true}).first().click();await change.waitFor({state:'hidden'});
    // The selected subscriber has one path through its cards; the other ribbons are dimmed.
    const path=canvas.locator('path.sankey-path');await path.waitFor({state:'attached'});
    assert.equal(await path.count(),1,'one path');
    assert.equal(await canvas.locator('path.sankey-ribbon:not(.dim)').count(),0,'every ribbon is dimmed');
    assert.equal((await path.getAttribute('d')).match(/C/g).length,4,'WAN, LibreQoS, distro, profile, and service: four curves');
    // The speed steps of account-02: each source, the text it read, and the result (UX Phase 4B).
    const steps2=page.getByRole('region',{name:'Subscriber account-02'}).getByRole('list',{name:'Speed steps'});
    assert.deepEqual(await steps2.locator('li').allInnerTexts(),['Active comment: empty','Profile comment "VIP gold": no valid rate','Profile name "PPP-100M": used · 100 / 50 Mbps']);
    // The steps sit under the Speed value they explain (design 7.4).
    assert.equal(await page.getByRole('region',{name:'Subscriber account-02'}).locator('div:has(> dt:text-is("Speed")) ul[aria-label="Speed steps"]').count(),1,'the steps are in the Speed item');
    await page.getByRole('region',{name:'Subscriber account-02'}).getByText(/^WAN North · Allocation · since \d\d:\d\d$/).waitFor();
    // An offline subscriber has no path.
    await panel.getByRole('button',{name:'Select account-04',exact:true}).click();
    await page.getByRole('region',{name:'Subscriber account-04'}).getByText('Offline. No path on the canvas.',{exact:true}).waitFor();
    assert.equal(await page.getByRole('region',{name:'Subscriber account-04'}).getByRole('list',{name:'Speed steps'}).count(),0,'no step list without an explanation');
    assert.equal(await path.count(),0,'no path for an offline subscriber');
    // The Service card stays selected: only its own ribbons stay bright.
    assert.ok(await canvas.locator('path.sankey-ribbon:not(.dim)').count()>0,'the path no longer dims every ribbon');
    // A locked topology writer disables the actions.
    await page.route('**/api/v1/topology',async r=>{const res=await r.fetch();const d=await res.json();d.writer='unknown';await r.fulfill({response:res,json:d});});
    await page.getByRole('button',{name:'Reload view',exact:true}).click();
    await page.getByRole('note').filter({hasText:'The shaping writer is unknown.'}).waitFor();
    await panel.getByRole('button',{name:'Select account-03',exact:true}).click();
    assert.equal(await card.getByRole('button',{name:'Change or release pin',exact:true}).isDisabled(),true,'no pin change while the writer is unknown');
    await page.unroute('**/api/v1/topology');await page.getByRole('button',{name:'Reload view',exact:true}).click();
    // Closing the panel clears the selection and the path.
    await panel.getByRole('button',{name:'Close subscribers',exact:true}).click();await panel.waitFor({state:'hidden'});
    assert.equal(await canvas.locator('path.sankey-path').count(),0,'no path after close');
    assert.ok(await canvas.locator('path.sankey-ribbon:not(.dim)').count()>0,'not every ribbon is dimmed after close');
    // Review fix 1: a reload shows the new values of a row with the same ID.
    let moved=false;
    await page.route('**/api/v1/topology/subscribers*',async r=>{const res=await r.fetch();const j=await res.json();
      if(moved)for(const x of j.items)if(x.name==='account-02')x.wan='tm-node-wan-south';
      await r.fulfill({response:res,json:j});});
    await tier.focus();await page.keyboard.press('Enter');await details.getByRole('button',{name:'Open subscribers',exact:true}).click();
    await panel.waitFor();await rows.nth(2).waitFor();
    moved=true;await filter.fill('account-0');await page.waitForTimeout(1500);
    assert.equal((await cells('account-02'))[4],'WAN South','the row shows its new WAN');
    await panel.getByRole('button',{name:'Select account-02',exact:true}).click();
    await page.getByRole('region',{name:'Subscriber account-02'}).getByText(/^WAN South( · |$)/).waitFor();
    // Review fix 2: the panel covers no canvas control.
    const pb=await panel.boundingBox();
    for(const sel of ['.canvas-zoom','.canvas-add-fab','.canvas-appearance','.sankey-minimap','.canvas-setup']){
      const l=page.locator(sel).first();if(!(await l.count())||!(await l.isVisible()))continue;
      const b=await l.boundingBox();
      assert.ok(b.y+b.height<=pb.y+1||b.y>=pb.y+pb.height-1||b.x+b.width<=pb.x+1||b.x>=pb.x+pb.width-1,`${sel} is outside the subscriber panel`);
    }
    await page.unroute('**/api/v1/topology/subscribers*');
    // Both search fields take at most 128 characters (the read refuses longer text).
    assert.equal(await filter.getAttribute('maxlength'),'128');
    assert.equal(await page.getByLabel('Find subscriber',{exact:true}).getAttribute('maxlength'),'128');
    // A new list clears the selection of the old list and its path.
    await panel.getByRole('button',{name:'Select account-03',exact:true}).click();await card.waitFor();
    const find2=page.getByLabel('Find subscriber',{exact:true});await find2.fill('192.0.2.16');await find2.press('Enter');
    await page.getByRole('region',{name:'Subscribers · "192.0.2.16"'}).waitFor();
    assert.equal(await page.getByRole('region',{name:'Subscriber account-03'}).count(),0,'no old card');
    assert.equal(await canvas.locator('path.sankey-path').count(),0,'no old path');
    // A rebalance move names the WAN it came from.
    await page.getByRole('region',{name:'Subscribers · "192.0.2.16"'}).getByRole('button',{name:'Select client-06',exact:true}).click();
    await page.getByRole('region',{name:'Subscriber client-06'}).getByText(/^WAN South · Rebalance from WAN North · since \d\d:\d\d$/).waitFor();
    await page.keyboard.press('Escape');
    // An online subscriber whose profile card is not in the Sankey: the card says why there is no path.
    await page.route('**/api/v1/topology/subscribers*',async r=>{const res=await r.fetch();const j=await res.json();
      for(const x of j.items)if(x.name==='account-02')x.node='tm-node-missing';await r.fulfill({response:res,json:j});});
    await tier.focus();await page.keyboard.press('Enter');await details.getByRole('button',{name:'Open subscribers',exact:true}).click();
    await panel.getByRole('button',{name:'Select account-02',exact:true}).click();
    await page.getByRole('region',{name:'Subscriber account-02'}).getByText('No path on the canvas: its WAN or profile card is not in the Sankey.',{exact:true}).waitFor();
    await page.unroute('**/api/v1/topology/subscribers*');
    // "Load more" reads each cursor once, also on a double click.
    let cursors=0;
    await page.route('**/api/v1/topology/subscribers*',async r=>{const url=new URL(r.request().url());
      if(url.searchParams.has('cursor')){cursors++;await new Promise(f=>setTimeout(f,400));await r.fulfill({json:{snapshot_id:'s',total:3,items:[],next_cursor:null}});return;}
      const res=await r.fetch();const j=await res.json();j.next_cursor='s~0~3';await r.fulfill({response:res,json:j});});
    await filter.fill('account');await panel.getByRole('button',{name:'Load more',exact:true}).waitFor();
    await panel.getByRole('button',{name:'Load more',exact:true}).dblclick();await page.waitForTimeout(1200);
    assert.equal(cursors,1,'one read for one cursor');
    await page.unroute('**/api/v1/topology/subscribers*');
    assert.deepEqual(errors,[]);
    console.log('subscriber table check passed');
  }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exit(1);});

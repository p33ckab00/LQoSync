// Synthetic loopback fixture only. No production account, router, or shaping write.
// Checks the Topology Sankey canvas: cards, WAN streams, popovers, automatic edits, modals, and narrow screens.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
(async()=>{
  const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});
  const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-topology-canvas';fs.mkdirSync(out,{recursive:true});
  try{
    const page=await browser.newPage({viewport:{width:1440,height:1000},colorScheme:'light'});
    const errors=[],edits=[],layouts=[],reads=[],proposals=[];
    page.on('pageerror',e=>errors.push(e.message));
    page.on('request',r=>{
      if(r.url().endsWith('/api/v1/topology/edits'))edits.push(JSON.parse(r.postData()));
      if(r.url().endsWith('/api/v1/topology/layout'))layouts.push(JSON.parse(r.postData()));
      if(r.url().endsWith('/api/v1/topology/reads'))reads.push(JSON.parse(r.postData()));
      // Only the one-time routing adoption is a reviewed change on the canvas.
      if(r.url().endsWith('/api/v1/topology/proposals')){const body=JSON.parse(r.postData());proposals.push(body.edit);
        if(body.edit.kind!=='wan.adopt')errors.push('a canvas edit used the review route');}
    });
    await page.goto('http://127.0.0.1:19581');
    await page.getByLabel('Username',{exact:true}).fill('browser-test');
    await page.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);
    await page.getByRole('button',{name:'Sign in',exact:true}).click();
    await page.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
    const canvas=page.getByRole('region',{name:/^Topology canvas\./});
    const cards=canvas.locator('.canvas-node');await cards.nth(3).waitFor();
    assert.equal(await cards.count(),4,'one card for each node: the two PPPoE placements are one card');
    // Sankey: one filled ribbon for each WAN stream between two cards. Width = configured capacity.
    const ribbons=canvas.locator('path.sankey-ribbon');await ribbons.nth(11).waitFor();
    assert.equal(await ribbons.count(),12,'each WAN stream passes Core, LibreQoS, and Distro to the groups and the service tiers');
    await canvas.locator('path.sankey-live').first().waitFor({state:'attached'});
    assert.ok(await canvas.locator('path.sankey-live').count()>=1,'a live band inside the capacity ribbons');
    assert.match(await canvas.locator('path.sankey-ribbon[data-from="tm-node-wan-north"]').getAttribute('d'),/Z$/);
    for(const [d,wan] of await ribbons.evaluateAll(ps=>ps.map(p=>[p.getAttribute('d'),p.dataset.wan]))){
      assert.match(d,/Z$/,'a ribbon is a closed shape');assert.ok(wan,'each ribbon names its WAN');}
    assert.equal(await page.locator('[data-metric]').getAttribute('data-metric'),'capacity');
    // A WAN card: configured capacity first, then the allocated share (the ribbon) and its percent.
    const wanText=await canvas.locator('.sankey-card[data-node-id="tm-node-wan-north"]').innerText();
    assert.match(wanText,/1000 Mbps[\s\S]*400 Mbps allocated · 40% allocated/,wanText);
    assert.match(await canvas.locator('.sankey-card[data-node-id="tm-node-wan-north"] .sankey-value').innerText(),/^1000 Mbps$/);
    const columns=await canvas.locator('.sankey-card').evaluateAll(cs=>Object.fromEntries(cs.map(c=>[c.dataset.nodeId,+c.dataset.column])));
    assert.deepEqual([columns['tm-node-wan-north'],columns['source:access-ppp'],columns['tier:ppp']],[1,4,5],'columns follow the paths: WAN, Profile, Service in the six columns');
    const boxes=await canvas.locator('.sankey-card').evaluateAll(cs=>cs.map(c=>c.getBoundingClientRect().toJSON()));
    for(const [i,a] of boxes.entries())for(const b of boxes.slice(i+1))
      assert.ok(a.right<=b.left||b.right<=a.left||a.bottom<=b.top||b.bottom<=a.top,'no card covers another card');
    assert.equal(await canvas.locator('[data-node-id="source:access-ppp"]').count(),1);
    assert.match(await canvas.getByRole('button',{name:/^PPPoE access,/}).getAttribute('aria-label'),/5 subscribers/);
    // Phase 3: six columns, Core → WAN → LibreQoS → Distro → Profile → Service, routers in the flow.
    const colOf=async id=>Number(await canvas.locator(`[data-node-id="${id}"]`).first().getAttribute('data-column'));
    const coreFlow=canvas.getByRole('button',{name:/^Core-01, Core, /});
    assert.equal(Number(await coreFlow.getAttribute('data-column')),0,'Core in column 0');
    assert.equal(await colOf('tm-node-wan-north'),1,'WAN in column 1');
    const lqosCard=canvas.getByRole('button',{name:/^LibreQoS, /});
    assert.equal(Number(await lqosCard.getAttribute('data-column')),2,'LibreQoS in column 2');
    assert.equal(Number(await canvas.getByRole('button',{name:/^Access-01, Distro, /}).getAttribute('data-column')),3,'Distro in column 3');
    assert.equal(await colOf('tier:ppp'),5,'Service in column 5');
    assert.equal(await canvas.locator('.sankey-column-head').count(),0,'no column headers');
    // No router shelf: a router outside the flow is a dashed Distro card; Add router is a FAB.
    assert.equal(await canvas.locator('.canvas-router-card, .canvas-add-router').count(),0,'no router shelf');
    const access02=canvas.locator('.sankey-flow-card[data-pending]').filter({hasText:'Access-02'});
    assert.equal(Number(await access02.getAttribute('data-column')),3,'a router with no sources waits in the Distro column');
    assert.match(await access02.innerText(),/No sources read yet/);
    assert.match(await canvas.locator('.sankey-flow-card[data-pending]').filter({hasText:'Spare-01'}).innerText(),/Disabled/);
    assert.equal(await canvas.locator('path.sankey-ribbon[data-from="distro:'+await access02.getAttribute('data-node-id').then(x=>x.slice(7))+'"]').count(),0,'a waiting router has no stream');
    await page.locator('.canvas-add-fab').waitFor();
    // Readable at the default fit on 1440 × 1000: the card name is at least 12 px on screen.
    const scale=await page.locator('.canvas-layer').evaluate(e=>new DOMMatrix(getComputedStyle(e).transform).a);
    const nameSize=await canvas.locator('[data-node-id="tm-node-wan-north"] strong').first().evaluate(e=>parseFloat(getComputedStyle(e).fontSize));
    assert.ok(nameSize*scale>=12,`card names are readable: ${nameSize} px × ${scale.toFixed(2)}`);
    // Fit view shows every card, and a resize keeps that overview (no jump to the readable zoom).
    {const inView=async why=>{await page.waitForTimeout(300);const v=await page.locator('.canvas-viewport').boundingBox();
       for(const id of ['core:','tier:ppp']){const c=await canvas.locator(`[data-node-id^="${id}"]`).first().boundingBox();
         assert.ok(c.x>=v.x-1&&c.x+c.width<=v.x+v.width+1,`${id} is in view ${why}`);}};
     await page.getByRole('button',{name:'Fit view',exact:true}).click();await inView('after Fit view');
     await page.setViewportSize({width:1430,height:1000});await inView('after a resize');
     await page.setViewportSize({width:1440,height:1000});await inView('after the resize back');}
    // A router outside the flow (disabled or new) opens from the Core step panel.
    {const t=page.locator('.canvas-setup-toggle');if(await t.getAttribute('aria-expanded')!=='true')await t.click();}
    await page.getByRole('navigation',{name:'Setup'}).getByRole('button',{name:/^Core router, /}).click();
    const corePanel=page.getByRole('dialog',{name:'Core router'});await corePanel.waitFor();
    await corePanel.getByRole('button',{name:'Configure Spare-01',exact:true}).waitFor();
    await page.keyboard.press('Escape');await corePanel.waitFor({state:'hidden'});
    await page.locator('.canvas-setup-toggle').click();
    // A click on a card shows details only; its cog opens the setup step (owner, 2026-11-29).
    await lqosCard.click();await page.getByRole('dialog',{name:'LibreQoS details'}).waitFor();
    assert.equal(await page.getByRole('dialog',{name:'LibreQoS',exact:true}).count(),0,'a card click opens no settings');
    await page.keyboard.press('Escape');
    await canvas.getByRole('button',{name:'Configure LibreQoS',exact:true}).click();
    const lqosPanel=page.getByRole('dialog',{name:'LibreQoS'});await lqosPanel.waitFor();
    await page.keyboard.press('Escape');await lqosPanel.waitFor({state:'hidden'});
    // A live poll (every 5 s) keeps the flow cards: keyboard focus stays on the card.
    let poll=0;
    await page.route('**/api/v1/topology/throughput',async r=>{const res=await r.fetch();const j=await res.json();poll++;
      for(const f of j.flows)f.down_bps+=poll*1000000;await r.fulfill({response:res,json:j});});
    await lqosCard.focus();const firstPoll=poll;
    while(poll<firstPoll+2)await page.waitForTimeout(500);
    await page.waitForTimeout(500);
    assert.equal(await page.evaluate(()=>document.activeElement?.getAttribute('data-node-id')),'lqos','focus stays on a flow card after a poll');
    await page.unroute('**/api/v1/topology/throughput');
    // A WAN whose source router is gone: the Core card says so, and opens the Core step, not an editor.
    await page.route('**/api/v1/topology',async route=>{
      const response=await route.fetch();const d=await response.json();
      const wanSources=new Set(d.nodes.filter(n=>n.kind==='wan').map(n=>n.source_id));
      for(const x of d.sources)if(wanSources.has(x.id))x.router_id='rtr-gone';
      await route.fulfill({response,json:d});
    });
    await page.getByRole('button',{name:'Reload view',exact:true}).click();
    const goneCard=canvas.getByRole('button',{name:/^rtr-gone, router not found, /});await goneCard.waitFor();
    assert.match(await goneCard.innerText(),/Router not found/,'the Core card says the router is not found');
    await canvas.getByRole('button',{name:'Configure rtr-gone',exact:true}).click();
    await corePanel.waitFor();
    assert.equal(await page.locator('.canvas-inline-card').count(),0,'no router editor for a missing router');
    await page.keyboard.press('Escape');await corePanel.waitFor({state:'hidden'});
    await page.unroute('**/api/v1/topology');
    await page.getByRole('button',{name:'Reload view',exact:true}).click();
    await coreFlow.waitFor();
    // A flow card at the minimum height (112 px) shows no content past its border.
    for(const over of await canvas.locator('.sankey-flow-card').evaluateAll(cs=>cs.map(c=>{const h=c.style.height;c.style.height='112px';const o=c.scrollHeight-c.clientHeight;c.style.height=h;return o;})))
      assert.ok(over<=0,`a short flow card overflows by ${over} px`);
    // Needs attention: no group on a clean fixture; read failures and fallback subscribers show.
    const statusChip0=page.locator('.sankey-chips .studio-status-chip');
    await statusChip0.click();
    assert.equal(await page.getByRole('list',{name:'Needs attention'}).count(),0,'no exception group on a clean view');
    await statusChip0.click();
    await page.route('**/api/v1/topology',async r=>{const res=await r.fetch();const d=await res.json();
      for(const c of d.collection)if(c.name==='Access-01')c.state='unreachable';d.subscribers_fallback=2;await r.fulfill({response:res,json:d});});
    await page.getByRole('button',{name:'Reload view',exact:true}).click();
    await statusChip0.click();
    const attention=page.getByRole('list',{name:'Needs attention'});await attention.waitFor();
    await attention.getByText('Router read failed: Access-01',{exact:true}).waitFor();
    await attention.getByText(/^2 subscribers in the fallback node/).waitFor();
    await attention.getByRole('button',{name:'Show',exact:true}).click();
    const fallbackTable=page.getByRole('region',{name:'Subscribers · fallback node'});await fallbackTable.waitFor();
    await fallbackTable.getByText('No subscribers in the fallback node.',{exact:true}).waitFor();
    await fallbackTable.getByRole('button',{name:'Close subscribers',exact:true}).click();await fallbackTable.waitFor({state:'hidden'});
    await page.unroute('**/api/v1/topology');await page.getByRole('button',{name:'Reload view',exact:true}).click();
    // Toolbar: text tabs, one status chip with its details, and the WAN legend.
    assert.match(await page.getByRole('navigation',{name:'Topology views'}).innerText(),/Sankey[\s\S]*Assignments[\s\S]*Policies[\s\S]*Changes/,'the tabs show their text');
    const chips=page.locator('.sankey-chips');
    const statusChip=chips.locator('.studio-status-chip');
    await statusChip.waitFor();
    assert.match(await statusChip.innerText(),/^(Applied · rev \d+|Not publishing · |No write yet|Applying)/,'one status chip');
    assert.equal(await chips.getByText(/^(Saved rev|Applied rev|Not applied)/).count(),0,'the old revision chips are gone');
    // The keyboard opens the details; Escape closes them and returns focus to the chip.
    await statusChip.focus();await page.keyboard.press('Enter');
    const details=page.locator('#studio-status-details');
    await details.waitFor();
    assert.equal(await statusChip.getAttribute('aria-expanded'),'true');
    assert.match(await details.innerText(),/Configuration: [\s\S]*Output: [\s\S]*Runtime: [\s\S]*Live traffic: /);
    await details.getByText(/^Live traffic: Live · \d+s ago$/).waitFor();
    // A live poll (each 5 s) updates the details in place: a screen reader keeps its position.
    const firstLine=await details.locator('li').first().elementHandle();
    await page.waitForTimeout(6500);
    assert.ok(await firstLine.evaluate(e=>e.isConnected),'the details stay mounted across a live poll');
    const size=page.viewportSize();
    await page.setViewportSize({width:390,height:844});
    const detailsBox=await details.boundingBox();
    assert.ok(detailsBox.x>=0&&detailsBox.x+detailsBox.width<=390,'the details fit a 390 px window');
    await page.setViewportSize(size);
    const legend=page.getByRole('list',{name:'WAN streams'});
    assert.deepEqual(await legend.locator('li').allInnerTexts(),['WAN North','WAN South']);
    // Profile and Service streams take the color of their service; the legend lists the services present.
    assert.ok(await canvas.locator('path.sankey-ribbon[data-service="ppp"][data-tone="ppp"]').count()>0,'a PPPoE stream has the PPPoE color');
    assert.equal(await canvas.locator('path.sankey-ribbon[data-to="lqos"][data-service]').count(),0,'a WAN stream has no service');
    assert.deepEqual(await page.getByRole('list',{name:'Services'}).locator('li').allInnerTexts(),['PPPoE','IPoE / DHCP']);
    const lb=await legend.boundingBox();
    for(const b of await canvas.locator('.sankey-card').evaluateAll(cs=>cs.map(c=>c.getBoundingClientRect().toJSON())))
      assert.ok(lb.x+lb.width<=b.left||b.right<=lb.x||lb.y+lb.height<=b.top||b.bottom<=lb.y,'the legend covers no card');
    // Data states, from a changed throughput reply.
    const rewrite=change=>page.route('**/api/v1/topology/throughput',async r=>{const res=await r.fetch();const j=await res.json();change(j);await r.fulfill({response:res,json:j});});
    await rewrite(j=>{j.complete=false;j.unmapped_hosts=3;});
    const partial=details.getByText('Live traffic: Partial',{exact:true});await partial.waitFor({timeout:12000});
    assert.match(await partial.getAttribute('title'),/3 hosts have no subscriber/);
    await page.unroute('**/api/v1/topology/throughput');
    await rewrite(j=>{j.stale=true;j.complete=false;j.reason='the host sample is old';});
    await details.getByText('Live traffic: No live traffic',{exact:true}).waitFor({timeout:12000});
    assert.equal(await page.locator('[data-metric]').getAttribute('data-metric'),'capacity','a stale sample keeps the capacity ribbons');
    assert.equal(await canvas.locator('path.sankey-ribbon').count(),12);
    assert.equal(await canvas.locator('path.sankey-live').count(),0,'no live band without a fresh sample');
    await page.unroute('**/api/v1/topology/throughput');
    await details.getByText(/^Live traffic: Live · /).waitFor({timeout:12000});
    // A gateway that stops answering: the kept sample turns stale and never stays "Live".
    await page.route('**/api/v1/topology/throughput',r=>r.abort());
    await details.getByText('Live traffic: No live traffic',{exact:true}).waitFor({timeout:12000});
    await page.unroute('**/api/v1/topology/throughput');
    await details.getByText(/^Live traffic: Live · /).waitFor({timeout:12000});
    await page.keyboard.press('Escape');
    await details.waitFor({state:'hidden'});
    assert.equal(await statusChip.getAttribute('aria-expanded'),'false');
    assert.ok(await statusChip.evaluate(b=>document.activeElement===b),'focus returns to the status chip');
    assert.equal(await page.getByText(/instance/i).count(),0,'the word instance never shows');
    // Setup strip: five steps from the router roles and the view. The fixture has no output
    // target, so LibreQoS is the first open step and shows its hint.
    const setup=page.getByRole('navigation',{name:'Setup'});
    await setup.waitFor();
    // One compact control; its steps open on demand, so it covers no card until opened.
    const toggle=setup.locator('.canvas-setup-toggle');
    assert.equal(await toggle.innerText(),'Setup 4 of 5 · LibreQoS');
    assert.equal(await toggle.getAttribute('aria-expanded'),'false');
    assert.equal(await setup.getByRole('listitem').count(),0,'the steps stay closed');
    await toggle.click();
    const stepTexts=async()=>(await setup.getByRole('listitem').allInnerTexts()).map(t=>t.replace(/\s+/g,' ').trim());
    assert.deepEqual(await stepTexts(),['✓ Core router','✓ WANs','3 LibreQoS','✓ Distro routers','✓ Services read']);
    assert.equal(await setup.locator('[aria-current="step"]').innerText().then(t=>t.replace(/\s+/g,' ').trim()),'3 LibreQoS');
    // A screen reader hears which steps are done.
    await setup.getByRole('button',{name:'WANs, done',exact:true}).waitFor();
    await setup.getByRole('button',{name:'LibreQoS, next step',exact:true}).waitFor();
    // B: a live poll keeps the control and its focus.
    await toggle.focus();const toggleHandle=await toggle.elementHandle();
    await page.waitForTimeout(6500);
    assert.ok(await toggleHandle.evaluate(e=>e.isConnected&&document.activeElement===e),'the setup control survives a poll with its focus');
    await page.getByText('Next step: LibreQoS is not detected. Check libreqos.target in the LQoSync configuration.',{exact:true}).waitFor();
    // Keyboard: a step opens its panel; Escape closes it and returns focus to the step.
    const wansStep=setup.getByRole('button',{name:/^WANs, /});
    await wansStep.focus();await page.keyboard.press('Enter');
    const wansPanel=page.getByRole('dialog',{name:'WANs'});await wansPanel.waitFor();
    await wansPanel.getByRole('group',{name:'WAN failover'}).waitFor();
    await wansPanel.getByRole('group',{name:'Routing lists'}).waitFor();
    await wansPanel.getByRole('button',{name:'Find WAN interfaces'}).first().waitFor();
    assert.equal(await wansPanel.getByRole('button',{name:'Discover sources'}).count(),0,'the WANs step shows only WAN reads');
    await page.keyboard.press('Escape');await wansPanel.waitFor({state:'hidden'});
    assert.ok(await wansStep.evaluate(b=>document.activeElement===b),'focus returns to the step');
    for(const [step,has] of [['Core router','Add router'],['LibreQoS','Not detected'],['Distro routers','The Rebalance icon on the canvas'],['Services read','Refresh observations']]){
      await setup.getByRole('button',{name:new RegExp('^'+step+', ')}).click();
      const panel=page.getByRole('dialog',{name:step});await panel.waitFor();
      await panel.getByText(has,{exact:false}).first().waitFor();
      await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});
    }
    // A cog opens a card's settings. A router card is itself the configure button; its card has
    // the discovery actions of that router only.
    await canvas.getByRole('button',{name:'Configure Core-01',exact:true}).click();
    const coreCard=page.getByRole('group',{name:'Core-01',exact:true});await coreCard.waitFor();
    const discover=coreCard.getByRole('region',{name:'Discover'});
    await discover.getByRole('button',{name:'Find WAN interfaces'}).waitFor();
    assert.equal(await discover.getByRole('heading',{name:'Access-02'}).count(),0,'only this router');
    assert.equal(await coreCard.getByRole('table',{name:'Group nodes'}).count(),0,'a core-only router has no group table');
    // The WANs hint path: Find WAN interfaces, then Add, shows the WAN form in this card.
    await discover.getByRole('button',{name:'Find WAN interfaces'}).click();
    await discover.getByText('WAN interfaces read.').first().waitFor({timeout:15000});
    await discover.getByRole('button',{name:'Add pppoe-out3 as a WAN',exact:true}).click();
    const cardWanForm=coreCard.locator('.canvas-wan-form');await cardWanForm.waitFor();
    assert.equal(await cardWanForm.getByLabel('Name').inputValue(),'pppoe-out3');
    await page.keyboard.press('Escape');await coreCard.waitFor({state:'hidden'});
    await canvas.getByRole('button',{name:'Configure WAN North',exact:true}).click();
    const wanSettings=page.getByRole('group',{name:'WAN North',exact:true});await wanSettings.waitFor();
    await page.keyboard.press('Escape');await wanSettings.waitFor({state:'hidden'});
    // A router opens from its step panel too, with or without a card on the canvas.
    await setup.getByRole('button',{name:/^Distro routers, /}).click();
    const distroPanel=page.getByRole('dialog',{name:'Distro routers'});await distroPanel.waitFor();
    // The distro card: the services it reads and its group nodes, read-only.
    await distroPanel.getByRole('button',{name:'Configure Access-01',exact:true}).click();
    const access01=page.getByRole('group',{name:'Access-01',exact:true});await access01.waitFor();
    await access01.getByText('Reads PPP · DHCP',{exact:true}).waitFor();
    const groups=access01.getByRole('table',{name:'Group nodes'});await groups.waitFor();
    assert.deepEqual(await groups.locator('thead th').allInnerTexts(),['Group','Source','Service','Factor','Allocation','Members']);
    assert.ok(await groups.locator('tbody tr').count()>=1,'one row for each group node of this router');
    assert.equal(await groups.locator('input,select,textarea').count(),0,'the group table is read-only');
    await access01.getByText('Speed calculation and factors for each profile come with the PPP speed settings.',{exact:true}).waitFor();
    await page.keyboard.press('Escape');await access01.waitFor({state:'hidden'});
    await setup.getByRole('button',{name:/^Distro routers, /}).click();await distroPanel.waitFor();
    await distroPanel.getByRole('button',{name:'Configure Access-02',exact:true}).click();
    const accessCard=page.getByRole('group',{name:'Access-02',exact:true});await accessCard.waitFor();
    await page.keyboard.press('Escape');await accessCard.waitFor({state:'hidden'});
    // Review Focus 1: a slow router list shows loading, a failed one shows its error, never steps.
    await page.route('**/api/v1/routers',async r=>{await new Promise(z=>setTimeout(z,4000));await r.continue().catch(()=>{});});
    await page.reload();
    await page.getByRole('navigation',{name:'Setup'}).getByText('Loading routers…',{exact:true}).waitFor();
    await page.unroute('**/api/v1/routers');
    await page.route('**/api/v1/routers',r=>r.abort());
    await page.reload();
    await page.getByRole('navigation',{name:'Setup'}).getByText(/^Routers not loaded: /).waitFor();
    assert.equal(await page.locator('.canvas-setup-step').count(),0,'no step state without the router list');
    await page.unroute('**/api/v1/routers');
    // A complete install: the strip collapses to one button that expands it again.
    await page.route('**/api/v1/topology',async r=>{const res=await r.fetch();const j=await res.json();j.output_target='v3_pair';await r.fulfill({response:res,json:j});});
    await page.reload();
    const done=page.getByRole('navigation',{name:'Setup'}).getByRole('button',{name:'Setup ✓'});
    await done.waitFor();
    assert.equal(await done.getAttribute('aria-expanded'),'false');
    await done.click();
    assert.deepEqual(await stepTexts(),['✓ Core router','✓ WANs','✓ LibreQoS','✓ Distro routers','✓ Services read']);
    await page.unroute('**/api/v1/topology');
    await page.reload();
    await canvas.locator('.canvas-node').nth(3).waitFor();
    // A setup step opens the panel that holds the parts of the old tools.
    const step=async name=>{{const t=page.locator('.canvas-setup-toggle');if(await t.getAttribute('aria-expanded')!=='true')await t.click();}await page.getByRole('navigation',{name:'Setup'}).getByRole('button',{name:new RegExp('^'+name+', ')}).click();
      const d=page.getByRole('dialog',{name});await d.waitFor();return d;};
    const dock=page.getByRole('toolbar',{name:'Topology tools'});
    // The tools whose content has a new place are gone; the Studio dialog stays until its checks move.
    assert.deepEqual(await dock.getByRole('button').evaluateAll(bs=>bs.map(b=>b.getAttribute('aria-label'))),
      ['Router source configuration','Preview and evidence','Configuration information','List view']);
    for(const name of ['Router source configuration','Preview and evidence']){
      const box=await dock.getByRole('button',{name,exact:true}).boundingBox();
      assert.ok(box.width>=44&&box.height>=44,`${name} target is at least 44 px`);
    }
    // Selection highlights the active relationship.
    const north=canvas.getByRole('button',{name:/^WAN North,/});
    await north.click();
    assert.equal(await north.getAttribute('aria-pressed'),'true');
    // UX Phase 5: the whole stream of WAN North lights, from the Core card down to the Service cards.
    assert.equal(await canvas.locator('path.sankey-ribbon.active').count(),5,'the stream of WAN North stands out: Core → WAN North → LibreQoS → Distro → Profile → Service');
    assert.ok(await canvas.locator('path.sankey-ribbon.active[data-to^="tier:"]').count()>0,'down to a Service card');
    // The popover: the card rate, one line for each WAN, and the way to the full settings.
    const pop=page.getByRole('dialog',{name:'WAN North details'});await pop.waitFor();
    await pop.getByText(/Mbps/).first().waitFor();
    await page.screenshot({path:`${out}/canvas-light.png`});
    assert.equal(await pop.getByRole('button',{name:'Open full settings',exact:true}).count(),0,'details only');
    await page.keyboard.press('Escape');
    await canvas.getByRole('button',{name:'Configure WAN North',exact:true}).click();
    await page.getByRole('group',{name:'WAN North',exact:true}).waitFor();
    await page.keyboard.press('Escape');await page.getByRole('group',{name:'WAN North',exact:true}).waitFor({state:'hidden'});
    // Escape closes the popover and keeps the focus on the card.
    await north.focus();await north.click();await pop.waitFor();
    await page.keyboard.press('Escape');await pop.waitFor({state:'hidden'});
    assert.equal(await north.evaluate(el=>el===document.activeElement),true,'focus stays on the card');
    // The card names its popover and reads its live value. Escape inside the popover returns focus to the card.
    await north.click();await pop.waitFor();
    assert.equal(await north.getAttribute('aria-describedby'),await pop.getAttribute('id'),'the card names its popover');
    assert.match(await north.getAttribute('aria-label'),/^WAN North, [\d.]+ Mbps,/,'the label reads the live value');
    await page.keyboard.press('Escape');await pop.waitFor({state:'hidden'});
    assert.equal(await north.evaluate(el=>el===document.activeElement),true,'Escape returns focus to the card');
    // The cog opens the inline editor; a Google Maps paste saves the full text.
    await canvas.getByRole('button',{name:'Configure WAN North',exact:true}).click();
    const dialog=page.getByRole('group',{name:'WAN North',exact:true});await dialog.waitFor();
    await dialog.getByLabel('Map type').selectOption('site');
    await page.waitForFunction(()=>true);
    const lat=dialog.getByLabel('Latitude',{exact:true});
    await lat.focus();
    await lat.evaluate(el=>{const dt=new DataTransfer();dt.setData('text','12.236199459585354, 122.02419129509887');
      el.dispatchEvent(new ClipboardEvent('paste',{clipboardData:dt,bubbles:true,cancelable:true}));});
    // Selecting Site saves the type at once; the paste then saves both coordinates together.
    for(let i=0;i<100&&!edits.some(e=>e.edit.location);i++)await page.waitForTimeout(100);
    const location=edits.find(e=>e.edit.kind==='node.location'&&e.edit.location);
    assert.ok(location,'the paste saved a location edit');
    assert.deepEqual(location.edit,{kind:'node.location',node_id:'tm-node-wan-north',geo_type:'site',
      location:{latitude:'12.236199459585354',longitude:'122.02419129509887'}});
    assert.equal(await dialog.getByLabel('Longitude',{exact:true}).inputValue(),'122.02419129509887');
    assert.equal(await dialog.getByRole('button',{name:/^(Save|Approve|Confirm)/}).count(),0,'no approval step');
    await page.screenshot({path:`${out}/node-modal.png`});
    // While an editor is open, the setup steps stay disabled, as the dock tools do: a step panel
    // never opens over an editor draft.
    // The step list may be closed here; the CSS locator reads the hidden buttons too.
    assert.ok(await page.locator('.canvas-setup-step',{hasText:'WANs'}).isDisabled(),'steps wait for the editor');
    // Escape on the open status details closes only them: the editor stays and sends nothing.
    const editsBefore=edits.length;
    await statusChip.click();await details.waitFor();
    await page.keyboard.press('Escape');await details.waitFor({state:'hidden'});
    await page.waitForTimeout(300);
    assert.ok(await dialog.isVisible(),'the editor stays open');
    assert.equal(edits.length,editsBefore,'Escape on the status details sends no edit');
    assert.ok(await statusChip.evaluate(b=>document.activeElement===b),'focus stays on the status chip');
    // Escape closes the editor and returns focus to the cog that opened it.
    await page.keyboard.press('Escape');await dialog.waitFor({state:'hidden'});
    await page.waitForFunction(()=>document.activeElement?.getAttribute('aria-label')==='Configure WAN North');
    // An invalid coordinate stays a draft with an inline error and sends nothing.
    const sent=edits.length;
    await page.keyboard.press('Enter');await dialog.waitFor();
    await dialog.getByLabel('Latitude',{exact:true}).fill('95');
    await dialog.getByLabel('Longitude',{exact:true}).fill('121.5');
    await dialog.getByLabel('Longitude',{exact:true}).press('Tab');
    await dialog.getByRole('alert').filter({hasText:'latitude must be from -90 to 90'}).waitFor();
    assert.equal(edits.length,sent,'an invalid location is not sent');
    await dialog.getByRole('button',{name:'Close card',exact:true}).click();await dialog.waitFor({state:'hidden'});
    await page.waitForFunction(()=>document.activeElement?.getAttribute('aria-label')==='Configure WAN North');
    const focused=await page.evaluate(()=>document.activeElement?.getAttribute('aria-label')||document.activeElement?.tagName);
    assert.equal(focused,'Configure WAN North',`Close returns focus to the cog, not ${focused}`);
    await page.keyboard.press('Enter');await dialog.waitFor();
    assert.equal(await dialog.getByLabel('Latitude',{exact:true}).inputValue(),'95','the invalid draft stays');
    await dialog.getByRole('alert').waitFor();
    await page.keyboard.press('Escape');
    // Inventory: discovery adds nothing until a WAN is placed.
    const readsBefore=reads.length;
    const inventory=await step('WANs');
    assert.equal(await inventory.locator('.canvas-wan-form').count(),0,'a closed router card leaves no WAN form behind');
    // One section for each router. Opening reads no router; Find reads only that router.
    const core=inventory.getByRole('region',{name:'Core-01',exact:true});await core.waitFor();
    await inventory.getByRole('region',{name:'Access-01',exact:true}).waitFor();
    assert.equal(reads.length,readsBefore,'opening the inventory reads no router');
    const coreWans=core.getByRole('table',{name:'WAN interfaces'});
    await coreWans.getByRole('row',{name:/pppoe-out1/}).getByText('On canvas as WAN North').waitFor();
    await coreWans.getByRole('row',{name:/pppoe-out3/}).getByText('Default route, not configured').waitFor();
    await core.getByRole('button',{name:'Find WAN interfaces',exact:true}).click();
    await inventory.getByText('WAN interfaces read.').first().waitFor({timeout:15000});
    assert.deepEqual(reads.at(-1).routers,['lq3-00000000000000c1'],'only this router is read');
    assert.equal(await coreWans.getByRole('row',{name:/pppoe-out3/}).count(),1,'an interface shows once');
    await page.screenshot({path:`${out}/inventory.png`});
    await core.getByRole('button',{name:'Add pppoe-out3 as a WAN',exact:true}).click();
    assert.equal(edits.filter(e=>e.edit.kind==='wan.create').length,0,'discovery attaches nothing');
    await inventory.getByLabel('Download Mbps').fill('300');await inventory.getByLabel('Upload Mbps').fill('100');
    await inventory.getByRole('button',{name:'Add WAN to canvas',exact:true}).click();
    await page.waitForFunction(()=>[...document.querySelectorAll('[role=status]')].some(s=>s.textContent.includes('Saved revision')));
    const wan=edits.find(e=>e.edit.kind==='wan.create');
    assert.equal(wan.edit.endpoint_ref,'pppoe-out3');assert.equal(wan.edit.down_mbps,300);
    await page.keyboard.press('Escape');
    // Allocation: the topology default and the mode of one group save one edit each.
    const ppp=canvas.getByRole('button',{name:/^PPPoE access,/});await ppp.click();
    const allocation=await step('Distro routers');
    const wait=async kind=>{for(let i=0;i<100&&!edits.some(e=>e.edit.kind===kind);i++)await page.waitForTimeout(100);
      return edits.filter(e=>e.edit.kind===kind).at(-1)?.edit;};
    const topo=allocation.getByRole('group',{name:'Topology default'});
    assert.equal(await topo.getByLabel(/^Equal subscriber count/).isChecked(),true,'count is the default');
    await topo.getByLabel(/^Quality/).check();
    assert.deepEqual(await wait('allocation.default'),{kind:'allocation.default',mode:'quality'});
    const own=allocation.getByLabel('Mode of PPPoE access');
    assert.equal(await own.inputValue(),'','the group follows the topology default');
    await own.selectOption('count');
    assert.deepEqual(await wait('group.allocation'),{kind:'group.allocation',source_id:'access-ppp',mode:'count'});
    const groupEdits=edits.filter(e=>e.edit.kind==='group.allocation').length;
    await own.selectOption('');
    for(let i=0;i<100&&edits.filter(e=>e.edit.kind==='group.allocation').length===groupEdits;i++)await page.waitForTimeout(100);
    assert.deepEqual(edits.filter(e=>e.edit.kind==='group.allocation').at(-1).edit,{kind:'group.allocation',source_id:'access-ppp',mode:null});
    await page.keyboard.press('Escape');await allocation.waitFor({state:'hidden'});
    // WAN health is text on the WAN cards.
    await north.locator('.canvas-node-health').filter({hasText:'Up, 87%'}).waitFor();
    assert.match(await north.getAttribute('aria-label'),/, 24 routed[,.]/,'the routed count is in the card name');
    // The WAN modal names its routing list. A change saves one node.address_list edit.
    const southCard=canvas.getByRole('button',{name:/^WAN South,/});
    await canvas.getByRole('button',{name:'Configure WAN South',exact:true}).click();
    const southDialog=page.getByRole('group',{name:'WAN South',exact:true});await southDialog.waitFor();
    const list=southDialog.getByLabel('Address list');
    assert.equal(await list.inputValue(),'via-WAN-South');
    await list.fill('via-pldt');await list.press('Tab');
    for(let i=0;i<100&&!edits.some(e=>e.edit.kind==='node.address_list');i++)await page.waitForTimeout(100);
    assert.deepEqual(edits.find(e=>e.edit.kind==='node.address_list').edit,{kind:'node.address_list',node_id:'tm-node-wan-south',list:'via-pldt'});
    await page.keyboard.press('Escape');await southDialog.waitFor({state:'hidden'});
    const south=canvas.getByRole('button',{name:/^WAN South,/});
    await south.locator('.canvas-node-health').filter({hasText:'Waiting for Rebalance'}).waitFor();
    // Settings: automatic failback and the manual return save one edit each.
    const settings=await step('WANs');
    const failback=settings.getByLabel('Automatic failback');
    assert.equal(await failback.isChecked(),true);
    await failback.uncheck();
    assert.deepEqual(await wait('failback.auto'),{kind:'failback.auto',enabled:false});
    // UX Phase 5: the one Rebalance icon on the canvas returns them; no button here.
    assert.equal(await settings.getByRole('button',{name:'Return subscribers to recovered WANs',exact:true}).count(),0);
    // Routing lists: the last write as text, and the one-time adoption as a reviewed change.
    await settings.getByText('Written · 24 entries · 3 added, 1 changed, 0 removed').waitFor();
    await page.screenshot({path:`${out}/settings-failback.png`});
    await settings.getByRole('button',{name:'Adopt current routing',exact:true}).click();
    const adoptDialog=page.getByRole('dialog',{name:'Adopt current WAN routing'});await adoptDialog.waitFor();
    await adoptDialog.getByRole('button',{name:'Review change',exact:true}).click();
    await adoptDialog.getByRole('button',{name:'Save change',exact:true}).waitFor({timeout:15000});
    assert.deepEqual(proposals,[{kind:'wan.adopt'}],'one reviewed adoption');
    await adoptDialog.getByRole('button',{name:'Back to the change',exact:true}).click();
    await adoptDialog.getByRole('button',{name:'Cancel',exact:true}).click();await adoptDialog.waitFor({state:'hidden'});
    await step('WANs');
    await page.keyboard.press('Escape');await settings.waitFor({state:'hidden'});
    // Preview is read-only.
    const count=edits.length;
    await dock.getByRole('button',{name:'Preview and evidence',exact:true}).click();
    await page.getByRole('dialog',{name:'Preview and evidence'}).getByText('Read-only.',{exact:false}).waitFor();
    await page.keyboard.press('Escape');
    assert.equal(edits.length,count,'preview sends nothing');
    // Automatic placement: router badge, auto chip, router select, and Inventory status.
    const dhcp=canvas.getByRole('button',{name:/^DHCP access,/});
    await dhcp.locator('.canvas-node-router').filter({hasText:'Router Access-01'}).waitFor();
    await north.locator('.canvas-node-auto').filter({hasText:'+2 auto'}).waitFor();
    await canvas.getByRole('button',{name:'Configure DHCP access',exact:true}).click();
    const dhcpDialog=page.getByRole('group',{name:'DHCP access',exact:true});await dhcpDialog.waitFor();
    const routerOf=d=>d.getByLabel('Access router');
    await routerOf(dhcpDialog).locator('option').nth(2).waitFor({state:'attached'});
    assert.deepEqual(await routerOf(dhcpDialog).locator('option').allTextContents(),['None','Access-01','Core-01'],
      'the own router and routers without a router node');
    const before2=edits.length;
    await routerOf(dhcpDialog).selectOption('');
    for(let i=0;i<100&&edits.length===before2;i++)await page.waitForTimeout(100);
    const routerEdits=edits.slice(before2).filter(e=>e.edit.kind==='node.router');
    assert.deepEqual(routerEdits.map(e=>e.edit),[{kind:'node.router',node_id:'tm-node-dhcp-south',router_id:null}],'one router edit');
    await page.keyboard.press('Escape');await dhcpDialog.waitFor({state:'hidden'});
    // A refused family edit keeps the draft and shows the service sentence at the select.
    await canvas.getByRole('button',{name:'Configure PPPoE access',exact:true}).click();
    const pppDialog=page.getByRole('group',{name:'PPPoE access',exact:true});await pppDialog.waitFor();
    await routerOf(pppDialog).locator('option').nth(1).waitFor({state:'attached'});
    assert.deepEqual(await routerOf(pppDialog).locator('option').allTextContents(),['None','Core-01'],
      'a router with a router node elsewhere is not offered');
    await routerOf(pppDialog).selectOption('lq3-00000000000000c1');
    await pppDialog.locator('#canvas-router-error').filter({hasText:'branch of another router'}).waitFor({timeout:15000});
    await page.getByRole('status').filter({hasText:'Not saved: PPPoE access is in the branch'}).first().waitFor();
    assert.equal(await routerOf(pppDialog).inputValue(),'lq3-00000000000000c1','the draft stays');
    assert.equal(await routerOf(pppDialog).evaluate(el=>el===document.activeElement),true,'focus is on the select');
    const described=await routerOf(pppDialog).getAttribute('aria-describedby');
    assert.ok(described&&await page.locator(`#${described}`).isVisible(),'the error describes the select');
    await page.screenshot({path:`${out}/router-refused.png`});
    const refusedSent=edits.length;
    await page.keyboard.press('Escape');await pppDialog.waitFor({state:'hidden'});
    // The canvas returns focus in the next frame: wait for it, then assert it.
    await page.waitForFunction(()=>document.activeElement?.getAttribute('aria-label')==='Configure PPPoE access',null,{timeout:2000}).catch(()=>{});
    assert.equal(await page.evaluate(()=>document.activeElement?.getAttribute('aria-label')),'Configure PPPoE access','Escape returns focus to the cog');
    await page.waitForTimeout(600);
    assert.equal(edits.length,refusedSent,'closing does not send the refused draft again');
    const inv=await step('Services read');
    // Each source has one state and one action in its router section.
    const srcs=inv.getByRole('region',{name:'Access-01',exact:true}).getByRole('table',{name:'Subscriber sources'});
    await srcs.getByRole('row',{name:/PPPoE Silver/}).getByText('Auto: WAN North',{exact:true}).waitFor();
    await srcs.getByRole('row',{name:/DHCP guest/}).getByText('Not on canvas',{exact:true}).waitFor();
    await srcs.getByRole('row',{name:/PPPoE Trial/}).getByText('Not read',{exact:true}).waitFor();
    await srcs.getByRole('row',{name:/PPPoE access/}).getByText('On canvas',{exact:true}).waitFor();
    // Discover sources: a found source joins the section of its router.
    await inv.getByRole('button',{name:'Discover sources',exact:true}).click();
    await srcs.getByRole('button',{name:'Add source Hotspot Access-01'}).waitFor({timeout:15000});
    await page.setViewportSize({width:390,height:800});
    assert.ok(await page.evaluate(()=>document.scrollingElement.scrollWidth<=390),'no sideways scroll at 390 px');
    await srcs.locator('thead').waitFor({state:'hidden'});
    assert.equal(await srcs.locator('thead').isVisible(),false,'narrow rows stack, without a header row');
    await page.screenshot({path:`${out}/inventory-390.png`});
    await page.setViewportSize({width:1440,height:1000});
    // Show selects the card on the canvas and closes the inventory.
    await srcs.getByRole('button',{name:'Show PPPoE access on the canvas'}).click();
    await inv.waitFor({state:'hidden'});
    assert.equal(await ppp.getAttribute('aria-pressed'),'true');
    // Live source canvas. One helper waits for the next edit of a kind.
    const edit=async kind=>{for(let i=0;i<100;i++){const e=edits.find(x=>x.edit.kind===kind&&!x.seen);if(e){e.seen=true;return e.edit;}await page.waitForTimeout(100);}
      throw new Error(`no ${kind} edit`);};
    // A default-route interface without a WAN node is a "not configured" card; it opens the WAN form.
    const candidate=canvas.getByRole('button',{name:/^pppoe-out3 on Core-01, WAN, not configured/});
    await candidate.click();
    const wanCard=page.locator('.canvas-inline-card');await wanCard.getByRole('heading',{name:'New WAN · pppoe-out3'}).waitFor();
    assert.equal(await page.locator('dialog[open]').count(),0,'the WAN card opens inline');
    await page.keyboard.press('Escape');await wanCard.waitFor({state:'detached'});
    // Add link from: the card settings add a second WAN parent (the old connector drag).
    await canvas.getByRole('button',{name:'Configure DHCP access',exact:true}).click();await dhcpDialog.waitFor();
    await dhcpDialog.getByLabel('Add link from').selectOption({label:'WAN North'});
    assert.deepEqual(await edit('node.instance_add'),{kind:'node.instance_add',node_id:'tm-node-dhcp-south',parent:'tm-node-wan-north'});
    await page.keyboard.press('Escape');await dhcpDialog.waitFor({state:'hidden'});
    // Router card settings: exclusion from the network tree, and a link to the Routers screen.
    await canvas.getByRole('button',{name:'Configure DHCP access',exact:true}).click();await dhcpDialog.waitFor();
    await dhcpDialog.getByRole('link',{name:'Router connection settings'}).waitFor();
    await dhcpDialog.getByLabel(/^Exclude from network tree/).check();
    assert.deepEqual(await edit('node.tree_exclude'),{kind:'node.tree_exclude',node_id:'tm-node-dhcp-south',excluded:true});
    await page.keyboard.press('Escape');await dhcpDialog.waitFor({state:'hidden'});
    // Do not read: a two-step action in the group modal.
    await canvas.getByRole('button',{name:'Configure PPPoE access',exact:true}).click();await pppDialog.waitFor();
    await pppDialog.getByRole('button',{name:'Do not read',exact:true}).click();
    await pppDialog.getByRole('button',{name:'Confirm do not read',exact:true}).click();
    assert.deepEqual(await edit('source.exclude'),{kind:'source.exclude',source_id:'access-ppp',excluded:true});
    await pppDialog.waitFor({state:'hidden'});
    // The Excluded list reads a source again.
    const excluded=await step('Services read');
    await excluded.getByRole('button',{name:'Read PPPoE Trial again',exact:true}).click();
    assert.deepEqual(await edit('source.exclude'),{kind:'source.exclude',source_id:'access-ppp-trial',excluded:false});
    await page.keyboard.press('Escape');await excluded.waitFor({state:'hidden'});
    // A ribbon: a click shows its stream. Links change only in the card settings.
    await canvas.locator('path.sankey-ribbon[data-to="source:access-ppp"][data-wan="tm-node-wan-north"]').first().dispatchEvent('click');
    const stream=page.getByRole('dialog',{name:'Stream details'});await stream.waitFor();
    // The stream names its cards by name: a router or LibreQoS, never a card ID.
    await stream.getByText(/^WAN North · (Access-01|LibreQoS) → PPPoE access$/).waitFor();
    assert.doesNotMatch(await stream.innerText(),/(core|distro):|lqos/,'no card ID in the stream details');
    await stream.getByText(/Mbps down/).waitFor();
    assert.equal(await page.getByRole('button',{name:'Remove link',exact:true}).count(),0,'no link removal on the canvas');
    await page.keyboard.press('Escape');await stream.waitFor({state:'hidden'});
    // By keyboard: the card settings list the lines as text, each with Remove link.
    await canvas.getByRole('button',{name:'Configure PPPoE access',exact:true}).click();await pppDialog.waitFor();
    const links=pppDialog.getByRole('group',{name:'Links'});
    await links.getByText('WAN North · 3 subscribers').waitFor();
    await links.getByText('WAN South · 2 subscribers').waitFor();
    assert.equal(await pppDialog.getByText(/Add another/).count(),0,'no Add another parent field');
    await links.getByRole('button',{name:'Remove link from WAN North'}).focus();await page.keyboard.press('Enter');
    assert.deepEqual(await edit('link.remove'),{kind:'link.remove',parent:'tm-node-wan-north',child:'tm-node-ppp-north'});
    await page.keyboard.press('Escape');await pppDialog.waitFor({state:'hidden'});
    // UX Phase 5: the one Rebalance is the canvas icon (studio-failover-check); the WANs step has
    // no Rebalance routing button.
    await step('WANs');
    assert.equal(await settings.getByRole('button',{name:'Rebalance routing',exact:true}).count(),0);
    await page.keyboard.press('Escape');await settings.waitFor({state:'hidden'});
    // List view by keyboard: editing opens on the canvas and returns to the list.
    const listButton=page.getByRole('button',{name:'List view',exact:true});
    await listButton.focus();await page.keyboard.press('Enter');
    const cardList=page.getByRole('list',{name:'Topology cards'});await cardList.waitFor();
    await cardList.getByRole('button',{name:/^WAN North/}).focus();await page.keyboard.press('Enter');
    await dialog.waitFor();await cardList.waitFor({state:'hidden'});
    await page.keyboard.press('Escape');await dialog.waitFor({state:'hidden'});
    await cardList.getByRole('button',{name:/^pppoe-out3 on Core-01/}).waitFor();
    await listButton.click();await cardList.waitFor({state:'hidden'});
    // Fit keeps every card inside the viewport.
    await page.getByRole('button',{name:'Fit view',exact:true}).click();
    const view=await canvas.boundingBox();
    for(const b of await canvas.locator('.sankey-card').evaluateAll(cs=>cs.map(c=>c.getBoundingClientRect().toJSON())))
      assert.ok(b.left>=view.x-1&&b.right<=view.x+view.width+1&&b.top>=view.y-1&&b.bottom<=view.y+view.height+1,'Fit view shows every card');
    assert.equal(await page.locator('.sankey-minimap rect.sankey-minimap-card').count(),await canvas.locator('.sankey-card, .canvas-candidate').count(),'the minimap shows each card');
    // Infinite canvas: no scroll box; drag the background to pan anywhere; the wheel zooms at the cursor.
    assert.equal(await canvas.evaluate(v=>getComputedStyle(v).overflow),'hidden','no scrollbars');
    const vb=await canvas.boundingBox();
    const frameBox=await page.locator('.canvas-frame').boundingBox();
    assert.ok(vb.width>=frameBox.width-2&&vb.height>=frameBox.height-2,'the canvas fills its frame');
    const northBox=async()=>canvas.getByRole('button',{name:/^WAN North,/}).boundingBox();
    // A point on the empty background, found again before each drag because the cards move.
    const findEmpty=async()=>{const p=await canvas.evaluate(v=>{const r=v.getBoundingClientRect();
      for(let y=r.bottom-120;y>r.top+130;y-=20)for(let x=r.left+r.width*0.45;x<r.right-220;x+=20){
        const e=document.elementFromPoint(x,y);if(e&&(e===v||e.classList.contains('canvas-layer')||e.classList.contains('canvas-surface')||e.classList.contains('canvas-pan-ground')))return {x,y};}
      return null;});assert.ok(p,'an empty point on the canvas');return p;};
    let empty=await findEmpty();
    let before=await northBox();
    await page.mouse.move(empty.x,empty.y);await page.mouse.down();
    await page.mouse.move(empty.x+300,empty.y+220,{steps:6});await page.mouse.up();
    let after=await northBox();
    assert.ok(Math.abs(after.x-before.x-300)<2&&Math.abs(after.y-before.y-220)<2,`a background drag pans the canvas ${JSON.stringify([before,after])}`);
    assert.equal(await page.getByRole('dialog',{name:/details$/}).count(),0,'a drag opens no popover');
    before=after;empty=await findEmpty();
    await page.mouse.move(empty.x,empty.y);await page.mouse.down();
    await page.mouse.move(empty.x-900,empty.y-700,{steps:6});await page.mouse.up();
    after=await northBox();
    assert.ok(Math.abs(after.x-before.x+900)<2,'the canvas pans past any edge');
    const mm=await page.locator('.sankey-minimap').boundingBox(),mv=await page.locator('.sankey-minimap-view').boundingBox();
    assert.ok(mv.x>=mm.x-1&&mv.x+mv.width<=mm.x+mm.width+1&&mv.y>=mm.y-1&&mv.y+mv.height<=mm.y+mm.height+1,'the minimap shows the view far from the cards');
    await page.getByRole('button',{name:'Fit view',exact:true}).click();
    before=await northBox();
    await page.mouse.move(before.x+before.width/2,before.y+before.height/2);await page.mouse.wheel(0,-400);
    await page.waitForTimeout(100);
    assert.equal((await northBox()).width,before.width,'wheel events on a card button do not zoom');
    empty=await findEmpty();
    const worldAt=p=>canvas.evaluate((v,p)=>{const r=v.getBoundingClientRect(),m=new DOMMatrix(getComputedStyle(v.querySelector('.canvas-layer')).transform);return [(p.x-r.x-m.e)/m.a,(p.y-r.y-m.f)/m.a];},p);
    empty={x:Math.round(empty.x),y:Math.round(empty.y)};
    const worldBefore=await worldAt(empty);
    await page.mouse.move(empty.x,empty.y);await page.mouse.wheel(0,-400);
    await page.waitForFunction(w=>{const b=[...document.querySelectorAll('.sankey-card')].find(c=>c.dataset.nodeId==='tm-node-wan-north').getBoundingClientRect();return b.width>w+4},before.width);
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    const worldAfter=await worldAt(empty);
    assert.ok(worldBefore.every((n,i)=>Math.abs(n-worldAfter[i])<0.02),`background zoom keeps the world point below the cursor: ${JSON.stringify({empty,worldBefore,worldAfter})}`);
    const grid=await canvas.evaluate(v=>getComputedStyle(v).backgroundSize);
    assert.notEqual(grid,'24px 24px','the dot grid follows the zoom');
    // Keyboard: arrows pan, 0 fits.
    await canvas.focus();before=await northBox();
    await page.keyboard.press('ArrowRight');after=await northBox();
    assert.ok(after.x<before.x-20,'ArrowRight moves the view to the right');
    await page.keyboard.press('0');
    for(const b of await canvas.locator('.sankey-card').evaluateAll(cs=>cs.map(c=>c.getBoundingClientRect().toJSON())))
      assert.ok(b.left>=vb.x-1&&b.right<=vb.x+vb.width+1&&b.top>=vb.y-1&&b.bottom<=vb.y+vb.height+1,'0 fits every card');
    // A card that gets keyboard focus outside the view comes into view.
    empty=await findEmpty();
    await page.mouse.move(empty.x,empty.y);await page.mouse.down();
    await page.mouse.move(empty.x+1500,empty.y+900,{steps:4});await page.mouse.up();
    await canvas.locator('.sankey-card[data-node-id="tier:ppp"]').focus();
    const t=await canvas.locator('.sankey-card[data-node-id="tier:ppp"]').boundingBox();
    assert.ok(t.x>=vb.x&&t.x+t.width<=vb.x+vb.width&&t.y>=vb.y&&t.y+t.height<=vb.y+vb.height,'focus brings the card into view');
    await page.getByRole('button',{name:'Fit view',exact:true}).click();
    await page.setViewportSize({width:390,height:800});
    assert.ok(await page.evaluate(()=>document.scrollingElement.scrollWidth<=390),'no sideways scroll at 390 px');
    await page.setViewportSize({width:1440,height:1000});
    // Dark theme and a phone width: no sideways page scroll, and the modal fits.
    await page.emulateMedia({colorScheme:'dark'});await page.screenshot({path:`${out}/canvas-dark.png`});
    await page.setViewportSize({width:375,height:760});
    assert.ok(await page.evaluate(()=>document.scrollingElement.scrollWidth<=375),'no sideways scroll at 375 px');
    // The view is not fitted again after the resize: open the card by keyboard (card, Tab to its cog, Enter).
    await north.focus();await page.keyboard.press('Tab');await page.keyboard.press('Enter');await dialog.waitFor();
    const box=await dialog.boundingBox();assert.ok(box.width<=375&&box.x>=0,'the modal fits a phone');
    await page.keyboard.press('Escape');
    await page.setViewportSize({width:768,height:900});
    assert.ok(await page.evaluate(()=>document.scrollingElement.scrollWidth<=768),'no sideways scroll at 768 px');
    await page.emulateMedia({colorScheme:'light'});
    await page.setViewportSize({width:375,height:760});await north.focus();await page.keyboard.press('Tab');await page.keyboard.press('Enter');await dialog.waitFor();
    await page.screenshot({path:`${out}/node-modal-375.png`});
    assert.deepEqual(errors,[]);
    console.log('topology canvas check passed');
  }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exit(1);});

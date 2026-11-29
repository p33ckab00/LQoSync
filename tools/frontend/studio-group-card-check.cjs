// Isolated fixture: a group card shows the rules of its source policy, previews on the canvas,
// and splits one DHCP server into its own policy. Service v1 limits stay visible.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');const assert=require('node:assert/strict'),fs=require('node:fs');
(async()=>{const b=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-group-card';fs.mkdirSync(out,{recursive:true});let p;
try{
 p=await b.newPage({viewport:{width:1440,height:1000}});const errors=[],writes=[];
 p.on('pageerror',e=>errors.push(e.message));p.on('request',r=>{if(r.url().includes('/api/v1/')&&r.method()==='POST'&&!r.url().endsWith('/session'))writes.push({url:r.url(),body:r.postDataJSON()});});
 // The service lists every collected snapshot in source-config; the fixture keeps only its first one.
 let collectedSnapshot=null;
 await p.route('**/api/v1/topology/source-jobs',async r=>{const resp=await r.fetch(),op=await resp.json();if(op.source_result?.kind==='snapshot')collectedSnapshot=op.source_result;await r.fulfill({response:resp,json:op});});
 await p.route('**/api/v1/topology/operations/**',async r=>{const resp=await r.fetch(),op=await resp.json();if(op.source_result?.kind==='snapshot')collectedSnapshot=op.source_result;await r.fulfill({response:resp,json:op});});
 await p.route('**/api/v1/routers/*/source-config',async r=>{const resp=await r.fetch();if(!resp.ok()){await r.fulfill({response:resp});return;}const c=await resp.json();c.dhcp_servers=['site-a','site-b'];if(collectedSnapshot&&c.router_id===collectedSnapshot.router_id){const {kind,...ref}=collectedSnapshot;c.snapshots=[...c.snapshots.filter(x=>x.id!==ref.id),ref];}await r.fulfill({response:resp,json:c});});
 await p.goto('http://127.0.0.1:19581');await p.getByLabel('Username',{exact:true}).fill('browser-test');await p.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);await p.getByRole('button',{name:'Sign in',exact:true}).click();await p.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
 const card=p.locator('.canvas-inline-card');
 const rules=async node=>{const g=p.locator(`.sankey-card[data-node-id="${node}"]`);await g.locator('xpath=following-sibling::button[contains(@class,"canvas-card-cog")][1]').click();await card.waitFor();await card.getByRole('button',{name:'Source rules',exact:true}).click();await card.locator('.studio-group-rules').waitFor();};
 // The fixture candidate belongs to snapshot snap-fixture-0002: collect it from the router card.
 await p.getByRole('button',{name:'Configure Access-01',exact:true}).click();await card.getByRole('button',{name:'Sources',exact:true}).click();await card.getByRole('button',{name:'Discover',exact:true}).click();await card.getByText('snap-fixture-0002',{exact:true}).waitFor();await p.keyboard.press('Escape');await card.waitFor({state:'detached'});
 const collected=writes.length;
 // PPP: whole-policy rules, a fixed rate order, and no per-profile split.
 await rules('source:access-ppp');
 await card.getByRole('heading',{name:'PPPoE access · source rules'}).waitFor();
 assert.equal(await p.locator('dialog[open]').count(),0,'the group card opens no modal');
 assert.equal(await card.getByRole('navigation',{name:'Router configuration sections'}).count(),0,'no router tabs on a group card');
 const policy=card.getByLabel('Source policy',{exact:true});assert.match(await policy.locator('option:checked').innerText(),/PPPoE subscribers/);
 assert.ok(await card.getByRole('list',{name:'Rate order',exact:true}).locator('li').count()>0,'the rate order shows');
 assert.equal(await card.getByRole('button',{name:'Move rate up'}).count(),0,'v1 rate order is read-only');
 assert.equal(await card.getByLabel('DHCP server name',{exact:true}).count(),0,'no PPP profile split in v1');
 assert.match(await card.innerText(),/every PPP profile group of this policy/);
 await card.getByText('The parent applies to new groups only. Existing groups keep their place: move this group with its card settings.',{exact:true}).waitFor();
 await card.getByLabel('Download factor',{exact:true}).fill('1.25');assert.equal(writes.length,collected,'edits stay local');
 await p.screenshot({path:`${out}/group-card-ppp.png`});
 for(const width of [390]){await p.setViewportSize({width,height:1000});assert.ok(await card.locator('.canvas-inline-body').evaluate(e=>e.scrollWidth<=e.clientWidth+1),'no sideways scroll');await p.emulateMedia({colorScheme:'dark'});await p.screenshot({path:`${out}/group-card-ppp-390-dark.png`});await p.emulateMedia({colorScheme:'light'});}
 await p.setViewportSize({width:1440,height:1000});
 // Preview shows the candidate on the canvas.
 await card.getByRole('button',{name:'Preview draft',exact:true}).click();
 await p.locator('.studio-preview-card').first().waitFor({timeout:15000});
 const job=writes.find(w=>w.body.job?.kind==='evaluate');assert.ok(job,'preview evaluates the draft');
 const ppp=job.body.job.policies.find(x=>x.source==='ppp');assert.equal(ppp.capacity.down_factor,'1.25');
 await p.screenshot({path:`${out}/group-card-preview.png`});
 await p.getByRole('button',{name:'Edit source draft',exact:true}).click();await card.locator('.studio-group-rules').waitFor();
 assert.equal(await card.getByLabel('Download factor',{exact:true}).inputValue(),'1.25','the draft stays after preview');
 await p.keyboard.press('Escape');await card.waitFor({state:'detached'});
 // DHCP: own rules for one server copy the policy with a server filter and a lower priority.
 await rules('source:access-dhcp');
 assert.match(await card.getByLabel('Source policy',{exact:true}).locator('option:checked').innerText(),/DHCP clients/);
 await card.getByText('Observed in the last discovery: site-a, site-b.',{exact:true}).waitFor();assert.deepEqual(await card.locator('#studio-dhcp-servers option').evaluateAll(o=>o.map(x=>x.value)),['site-a','site-b']);assert.equal(await card.getByLabel('DHCP server name',{exact:true}).getAttribute('list'),'studio-dhcp-servers');
 await card.getByRole('button',{name:'Add own rules',exact:true}).click();await card.getByText('Enter the exact DHCP server name.',{exact:true}).waitFor();
 await card.getByLabel('DHCP server name',{exact:true}).fill('site-a');await card.getByRole('button',{name:'Add own rules',exact:true}).click();
 await card.getByText('Own rules added for site-a. Preview or save the configuration.',{exact:true}).waitFor();
 assert.match(await card.getByLabel('Source policy',{exact:true}).locator('option:checked').innerText(),/DHCP clients · site-a/);
 await card.getByText('3 of 32 source policies on this router.',{exact:true}).waitFor();
 await card.getByLabel('DHCP server name',{exact:true}).fill('site-a');await card.getByRole('button',{name:'Add own rules',exact:true}).click();await card.getByText('This server already has its own rules.',{exact:true}).waitFor();
 await card.getByLabel('Download capacity (bps)',{exact:true}).fill('300000000');
 await card.locator('.studio-own-rules').scrollIntoViewIfNeeded();await p.screenshot({path:`${out}/group-card-dhcp-own-rules.png`});
 const before=writes.length;await card.getByRole('button',{name:'Save configuration',exact:true}).click();
 for(let i=0;i<50&&!writes.slice(before).some(w=>w.body.edit?.kind==='router.sources_set');i++)await p.waitForTimeout(100);
 const set=writes.slice(before).find(w=>w.body.edit?.kind==='router.sources_set');assert.ok(set,'save sends the complete policy set');
 const policies=set.body.edit.policies;assert.equal(policies.length,3,'the set keeps every policy');
 const own=policies.find(x=>x.name==='DHCP clients · site-a');assert.deepEqual(own.filter,{kind:'match',field:'lease.server',op:'eq',value:{kind:'text',value:'site-a'}});
 assert.equal(own.priority,19);assert.equal(own.id,null);assert.equal(own.capacity.down_bps,'300000000');
 assert.equal(policies.find(x=>x.name==='DHCP clients').capacity.down_bps,'200000000','the base policy keeps its capacity');
 assert.deepEqual(errors,[]);console.log('PASS: group card rules, read-only v1 rate order, preview candidate on the canvas, DHCP own-server rules saved in the full set');
}catch(e){if(p)await p.screenshot({path:`${out}/group-card-failure.png`});throw e;}finally{await b.close();}})().catch(e=>{console.error(e);process.exit(1)});

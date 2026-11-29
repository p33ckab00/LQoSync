// Isolated fixture: the PPP order of one router with an on/off switch per source and own rules
// for one PPP profile (Phase 2 gaps 2 and 3). Save writes the router PPP settings first; the
// next Save sends the source policies.
const {chromium}=require(process.env.PLAYWRIGHT_MODULE||'playwright');const assert=require('node:assert/strict'),fs=require('node:fs');
(async()=>{const b=await chromium.launch({executablePath:process.env.CHROMIUM_PATH,headless:true,args:['--no-sandbox']});const out=process.env.ROUTERS_EVIDENCE_DIR||'/tmp/lqosync-ppp-speed';fs.mkdirSync(out,{recursive:true});let p;
try{
 p=await b.newPage({viewport:{width:1440,height:1000}});const errors=[],writes=[];
 p.on('pageerror',e=>errors.push(e.message));p.on('request',r=>{if(r.url().includes('/api/v1/')&&r.method()==='POST'&&!r.url().endsWith('/session'))writes.push({url:r.url(),body:r.postDataJSON()});});
 let collectedSnapshot=null,saved=null,patch=null;
 await p.route('**/api/v1/topology/source-jobs',async r=>{const resp=await r.fetch(),op=await resp.json();if(op.source_result?.kind==='snapshot')collectedSnapshot=op.source_result;await r.fulfill({response:resp,json:op});});
 await p.route('**/api/v1/topology/operations/**',async r=>{const resp=await r.fetch(),op=await resp.json();if(op.source_result?.kind==='snapshot')collectedSnapshot=op.source_result;await r.fulfill({response:resp,json:op});});
 // The base PPP policy has no filter and only rate sources of the PPP order; the service lists the observed PPP profiles and, after the
 // first Save, the saved router PPP settings.
 await p.route('**/api/v1/routers/*/source-config',async r=>{const resp=await r.fetch();if(!resp.ok()){await r.fulfill({response:resp});return;}const c=await resp.json();
   c.ppp_profiles=['Gold','Silver'];for(const x of c.policies)if(x.source==='ppp'){x.filter={kind:'all',rules:[]};x.rates=x.rates.filter(r=>!['profile_map','server_map','fallback'].includes(r.kind));}
   if(saved)c.ppp_speed=saved;
   if(collectedSnapshot&&c.router_id===collectedSnapshot.router_id){const {kind,...ref}=collectedSnapshot;c.snapshots=[...c.snapshots.filter(x=>x.id!==ref.id),ref];}
   await r.fulfill({response:resp,json:c});});
 await p.route('**/api/v1/routers/*',async r=>{if(r.request().method()!=='PATCH'){await r.fallback();return;}patch=r.request().postDataJSON();saved=patch.edit.ppp_speed;
   await r.fulfill({json:{code:'ok',message:'',reply:{router_id:'r',digest:'d',reload:'sent',warnings:[]}}});});
 await p.goto('http://127.0.0.1:19581');await p.getByLabel('Username',{exact:true}).fill('browser-test');await p.getByLabel('Password',{exact:true}).fill(process.env.BROWSER_TEST_PASSWORD);await p.getByRole('button',{name:'Sign in',exact:true}).click();await p.getByRole('navigation',{name:'Main navigation'}).getByRole('link',{name:'Topology',exact:true}).click();
 const card=p.locator('.canvas-inline-card');
 await p.getByRole('button',{name:'Configure Access-01',exact:true}).click();await card.getByRole('button',{name:'Sources',exact:true}).click();await card.getByRole('button',{name:'Discover',exact:true}).click();await card.getByText('snap-fixture-0002',{exact:true}).waitFor();await p.keyboard.press('Escape');await card.waitFor({state:'detached'});
 // The Distro card settings: its cog, then the PPP group rules.
 const g=p.locator('.sankey-card[data-node-id="source:access-ppp"]');await g.locator('xpath=following-sibling::button[contains(@class,"canvas-card-cog")][1]').click();await card.waitFor();await card.getByRole('button',{name:'Source rules',exact:true}).click();await card.locator('.studio-group-rules').waitFor();
 const order=card.getByRole('list',{name:'Rate order',exact:true});
 const switches=order.getByRole('switch');assert.ok(await switches.count()>=2,'a switch on each source');
 const first=switches.first();const label=await first.getAttribute('aria-label');assert.match(label,/^Read /);
 await first.click();assert.equal(await order.getByRole('switch',{name:label,exact:true}).getAttribute('aria-checked'),'false','off, in its place');
 const before=await order.locator('li').allInnerTexts();
 await order.getByRole('button',{name:/^Move .* down$/}).first().click();
 assert.notDeepEqual(await order.locator('li').allInnerTexts(),before,'the order moves');
 // Own rules for one PPP profile.
 await card.getByText('Observed in the last discovery: Gold, Silver.',{exact:true}).waitFor();
 await card.getByLabel('PPP profile name',{exact:true}).fill('Gold');await card.getByRole('button',{name:'Add own rules',exact:true}).click();
 await card.getByText('Own rules added for Gold. Preview or save the configuration.',{exact:true}).waitFor();
 await card.getByLabel('Download factor',{exact:true}).fill('0.5');await card.getByLabel('Upload factor',{exact:true}).fill('0.5');
 await p.screenshot({path:`${out}/ppp-order.png`});
 // Save: the changes first, for a confirmation; nothing is written yet.
 await card.getByRole('button',{name:'Save configuration',exact:true}).click();
 await card.getByText(/^These PPP speed settings change in the router configuration, and the live shaping uses them: .*Profile Gold: none → 0\.5\/0\.5.*Select Save configuration again to write them\.$/).first().waitFor();
 assert.equal(patch,null,'no router write before the confirmation');
 // The second Save writes the router PPP settings.
 await card.getByRole('button',{name:'Save configuration',exact:true}).click();
 for(let i=0;i<50&&!patch;i++)await p.waitForTimeout(100);
 assert.ok(patch,'Save writes the router PPP settings first');
 const s=patch.edit.ppp_speed;assert.equal(s.speed_sources_off.length,1);assert.equal(patch.edit.ppp_per_plan_node,true);
 assert.deepEqual(s.profiles,[{name:'Gold',download_factor:0.5,upload_factor:0.5}]);
 await card.getByText('PPP speed settings are saved in the router configuration. Save again to save the source policies.',{exact:true}).first().waitFor();
 // The next Save sends the policies with the Gold rules.
 const n=writes.length;await card.getByRole('button',{name:'Save configuration',exact:true}).click();
 for(let i=0;i<50&&!writes.slice(n).some(w=>w.body.edit?.kind==='router.sources_set');i++)await p.waitForTimeout(100);
 const set=writes.slice(n).find(w=>w.body.edit?.kind==='router.sources_set');assert.ok(set,'the second Save sends the policies');
 const gold=set.body.edit.policies.find(x=>x.filter?.field==='account.profile');assert.deepEqual(gold.filter.value,{kind:'text',value:'Gold'});
 assert.deepEqual(errors,[]);console.log('PASS: PPP order switches and moves, own profile rules, router settings saved before the policies');
}catch(e){if(p)await p.screenshot({path:`${out}/ppp-speed-failure.png`});throw e;}finally{await b.close();}})().catch(e=>{console.error(e);process.exit(1)});
